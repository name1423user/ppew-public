#!/usr/bin/env python3
"""GitHub の mutants run の missed を全件集め、`// mutants:` の印の無いものだけを出す。

使い方:
  python3 scripts/mutants_missed.py <run-id>            # gh run view <id> --log を読む
  python3 scripts/mutants_missed.py --log-file <path>   # 保存したログを読む
  python3 scripts/mutants_missed.py --selftest

GitHub の注釈は1ジョブ10件で切れるので、ログの `MISSED  ファイル:行:列: 変異` の行から集める。
印の判定は docs/MUTANTS.md の規則: 対象の行の直前（続く `//` の行をたどる）か、
それを含む関数の宣言の直前（`#[..]`・`///` をたどる）に `// mutants: equivalent|untested` がある。
印は作業ツリーのファイルを読むので、run と同じ版（main の最新）に居るときに使う。
終了コード: 印なし missed が 0 件なら 0、あれば 1。出力はファイル:行:列と変異の説明だけ（資料の文字列は出ない）。
"""
import re
import subprocess
import sys
from pathlib import Path

# GitHub のログでは ESC が文字の `^[` になっていることがある（実物で確認）。両方を落とす
ANSI = re.compile(r"(?:\x1b|\^\[)\[[0-9;]*m")
MISSED = re.compile(r"MISSED\s+(\S+?):(\d+):(\d+):\s*(.*)$")
MARK = re.compile(r"//\s*mutants:\s*(equivalent|untested)")
FN_IN = re.compile(r"\bin\s+(?:[\w<>'_ ]*::)?(\w+)\s*(?:in\s|$)")


def parse_log(text):
    """ログ全体から (ファイル, 行, 列, 説明) を重複なしで返す。"""
    seen, out = set(), []
    for raw in text.splitlines():
        m = MISSED.search(ANSI.sub("", raw))
        if not m:
            continue
        file, line, col, desc = m.group(1), int(m.group(2)), int(m.group(3)), m.group(4)
        desc = re.sub(r"\s+in\s+\d+s\s+build.*$", "", desc).strip()  # 末尾の所要時間を落とす
        key = (file, line, col, desc)
        if key not in seen:
            seen.add(key)
            out.append(key)
    return out


def fn_name(desc):
    """説明の末尾 `in Type::name` から関数名を取る。無ければ None。"""
    m = re.search(r"\bin\s+(?:[\w<>'_ ]*::)*(\w+)\s*$", desc)
    if m:
        return m.group(1)
    # 関数全体の置き換えは末尾に `in 関数名` が無い: `replace blank -> bool with false`（実物のログで確認）
    m = re.search(r"replace\s+(?:[\w<>'_ ]*::)*(\w+)\s*->", desc)
    return m.group(1) if m else None


def marked_above(lines, idx):
    """lines[idx]（0始まり）の直前に印があるか。`//` の続きの行と属性・説明の行をたどる。"""
    i = idx - 1
    while i >= 0:
        s = lines[i].strip()
        if MARK.search(s):
            return True
        if s.startswith("//") or s.startswith("#["):
            i -= 1
            continue
        return False
    return False


def is_marked(lines, line, desc):
    idx = line - 1
    if not (0 <= idx < len(lines)):
        return False
    if MARK.search(lines[idx]) or marked_above(lines, idx):
        return True
    name = fn_name(desc)
    if name:  # 関数全体に掛かる印: 上へ向かって `fn name` を探す
        pat = re.compile(r"\bfn\s+" + re.escape(name) + r"\b")
        for j in range(idx, -1, -1):
            if pat.search(lines[j]):
                return marked_above(lines, j)
    return False


def main(argv):
    if argv[:1] == ["--selftest"]:
        return selftest()
    if argv[:1] == ["--log-file"] and len(argv) == 2:
        text = Path(argv[1]).read_text(errors="replace")
    elif len(argv) == 1 and argv[0].isdigit():
        r = subprocess.run(["gh", "run", "view", argv[0], "--log"], capture_output=True, text=True)
        if r.returncode != 0:
            print("gh run view が失敗しました（run-id と gh の認証を確かめる）", file=sys.stderr)
            return 2
        text = r.stdout
    else:
        print(__doc__)
        return 2
    missed = parse_log(text)
    cache, unmarked, marked = {}, [], 0
    for file, line, col, desc in missed:
        if file not in cache:
            p = Path(file)
            cache[file] = p.read_text().splitlines() if p.is_file() else None
        lines = cache[file]
        if lines is not None and is_marked(lines, line, desc):
            marked += 1
        else:
            unmarked.append((file, line, col, desc))
    print(f"missed {len(missed)} 件（印あり {marked}、印なし {len(unmarked)}）")
    for file, line, col, desc in sorted(unmarked):
        print(f"{file}:{line}:{col}: {desc}")
    return 0 if not unmarked else 1


def selftest():
    log = (
        "mutants (3)\tcargo mutants\tT\t\x1b[31m\x1b[1mMISSED  \x1b[0m a.rs:5:9: replace \x1b[33m+\x1b[0m with * in \x1b[36mf\x1b[0m in 1s build + 2s test\n"
        "mutants (4)\tcargo mutants\tT\t\x1b[31m\x1b[1mMISSED  \x1b[0m a.rs:5:9: replace + with * in f in 1s build + 2s test\n"  # 重複
        "mutants (4)\tcargo mutants\tT\tMISSED  a.rs:9:5: replace g -> bool with true in g in 1s build\n"
        "mutants (4)\tcargo mutants\tT\tMISSED  a.rs:14:5: replace h -> u8 with 0 in Foo<'_>::h in 1s build\n"
        "mutants (4)\tcargo mutants\tT\tok\n"
    )
    ms = parse_log(log)
    assert len(ms) == 3, ms
    assert len(parse_log("T\t^[[31m^[[1mMISSED  ^[[0m b.rs:1:2: x in f in 1s build")) == 1
    assert fn_name("replace + with * in Foo<'_>::h") == "h" and fn_name("x in g") == "g"
    assert fn_name("replace blank -> bool with false") == "blank"
    assert fn_name("replace <impl std::fmt::Display for SaveError>::fmt -> std::fmt::Result with Ok(Default::default())") == "fmt"
    src = [
        "fn f() {",                               # 1
        "    // mutants: equivalent — 理由",       # 2
        "    // 続きの説明",                       # 3
        "    let _ = 1 + 2;",                      # 4
        "    let _ = 1 + 2;",                      # 5  印なし（f は関数全体の印も無い）
        "}",                                      # 6
        "// mutants: untested — 関数全体",         # 7
        "#[inline]",                              # 8
        "fn g() -> bool { true }",                # 9  関数全体の印
        "",                                       # 10
        "impl Foo {",                             # 11
        "    fn h(&self) -> u8 {",                # 12
        "        1",                              # 13
        "    }",                                  # 14
        "}",                                      # 15
    ]
    assert marked_above(src, 3) and not marked_above(src, 4)  # 4行目の直前（3→2）は印
    assert not is_marked(src, 5, "replace + with * in f")
    assert is_marked(src, 9, "replace g -> bool with true in g")
    assert not is_marked(src, 14, "replace h -> u8 with 0 in Foo<'_>::h")
    print("selftest OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

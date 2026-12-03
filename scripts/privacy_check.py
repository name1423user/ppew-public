#!/usr/bin/env python3
"""公開リポジトリに個人情報・見本・置いてはいけないファイルを入れないための検査（標準ライブラリだけ）。

使い方:
  python3 scripts/privacy_check.py --tree                 git が追跡・ステージ済みのファイル全部
  python3 scripts/privacy_check.py --push <remote> <local> push するコミットの範囲（中身・メッセージ・作者）
  python3 scripts/privacy_check.py --self-test            規則ごとの当たる例・当たらない例

終了コード 0=合格、1=不合格、2=使い方の誤り。出力は「ファイル:行: 規則名」だけで、当たった文字列は出さない。
禁止語の一覧: ローカルは ~/.config/ppew/privacy-denylist.txt、CI は環境変数 PPEW_PRIVACY_DENYLIST。
"""
from __future__ import annotations

import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path, PurePosixPath

REPO = Path(__file__).resolve().parent.parent
ZERO = "0" * 40
DENYLIST_FILE = Path.home() / ".config" / "ppew" / "privacy-denylist.txt"
FIXTURE_DIRS = [Path.home() / "forma-fixtures", Path.home() / "ppew-fixtures"]
# zip を展開して探すときの上限（壊れた・巨大な zip で止まらないように）
ZIP_MEMBER_MAX = 64 * 1024 * 1024
ZIP_TOTAL_MAX = 512 * 1024 * 1024

BANNED_NAMES = {".ds_store", "thumbs.db", "desktop.ini"}
BANNED_DIRS = {".check", "target", "mutants.out"}
OFFICE_EXTS = {".pptx", ".xlsx", ".xlsm", ".docx", ".potx", ".ppt", ".xls", ".doc", ".pdf", ".csv", ".tsv"}
ZIP_OFFICE_EXTS = {".pptx", ".xlsx", ".xlsm", ".docx", ".potx"}
PHOTO_EXTS = {".jpg", ".jpeg", ".heic", ".tif", ".tiff"}

HOME_RES = [
    ("mac", re.compile(r"/Users/([A-Za-z0-9._-]+)")),
    ("linux", re.compile(r"/home/([A-Za-z0-9._-]+)")),
    ("win", re.compile(r"[A-Za-z]:(?:\\\\|\\|/)Users(?:\\\\|\\|/)([A-Za-z0-9._ -]+?)(?=\\|/|\"|'|\s|$)")),
    # Claude の一時フォルダの名前（/private/tmp/claude-501/-Users-<名前>-...）
    ("mac", re.compile(r"-Users-([A-Za-z0-9._]+)-")),
]
EMAIL_RE = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}")


class Config:
    def __init__(self, data: dict):
        self.max_bytes = int(data.get("max_bytes", 1024 * 1024))
        self.large_allow = set(data.get("large_files_allow", []))
        self.office_dirs = list(data.get("office_dirs", ["tests/fixtures/"]))
        self.authors_allow = {a.casefold() for a in data.get("authors_allow", [""])}
        self.home_allow = {(k, n) for k, n in (x.split(":", 1) for x in data.get("home_names_allow", []))}
        self.email_suffix = [s.lower() for s in data.get("email_allow_suffixes", [])]
        self.email_exact = {s.lower() for s in data.get("email_allow_exact", [])}
        self.fixture_name_allow = set(data.get("fixture_name_allow", []))

    @staticmethod
    def load() -> "Config":
        with open(REPO / "privacy.json", encoding="utf-8") as f:
            return Config(json.load(f))


class Report:
    def __init__(self):
        self.lines: list[str] = []

    def hit(self, where: str, line: int, rule: str):
        self.lines.append(f"{where}:{line}: {rule}")

    @property
    def failed(self) -> bool:
        return bool(self.lines)


# ---------- 禁止語 ----------

class Denylist:
    def __init__(self, terms: list[str]):
        self.terms = terms  # (行番号は 1 始まりで index+1)
        self.pats: list[tuple[int, re.Pattern, re.Pattern]] = []
        for i, t in enumerate(terms):
            if not t:
                continue
            u8 = re.compile(re.escape(t.encode("utf-8")), re.IGNORECASE)
            u16 = re.compile(re.escape(t.encode("utf-16-le")), re.IGNORECASE)
            self.pats.append((i + 1, u8, u16))
            low = t.casefold()
            if low != t:
                self.pats.append((i + 1, re.compile(re.escape(low.encode("utf-8")), re.IGNORECASE),
                                  re.compile(re.escape(low.encode("utf-16-le")), re.IGNORECASE)))

    @staticmethod
    def parse(text: str) -> "Denylist":
        terms = []
        for raw in text.splitlines():
            s = raw.strip()
            terms.append("" if s.startswith("#") else s)
        return Denylist(terms)

    def empty(self) -> bool:
        return not self.pats

    def find(self, data: bytes) -> list[tuple[int, int]]:
        """(denylist の行, ファイルの行) の一覧。"""
        out = []
        for n, u8, u16 in self.pats:
            for m in u8.finditer(data):
                out.append((n, data.count(b"\n", 0, m.start()) + 1))
                break
            for m in u16.finditer(data):
                out.append((n, data.count(b"\n\x00", 0, m.start()) + 1))
                break
        return out

    def find_text(self, text: str) -> list[int]:
        f = text.casefold()
        return sorted({n for n, *_ in self.pats if self.terms[n - 1].casefold() in f})


def load_denylist(rep: Report) -> Denylist | None:
    env = os.environ.get("PPEW_PRIVACY_DENYLIST")
    if env is not None and env.strip():
        d = Denylist.parse(env)
    elif os.environ.get("CI") or env is not None:
        rep.hit("PPEW_PRIVACY_DENYLIST", 0, "禁止語の一覧がありません（CI の secret が空）")
        return None
    else:
        try:
            d = Denylist.parse(DENYLIST_FILE.read_text(encoding="utf-8"))
        except OSError:
            rep.hit("~/.config/ppew/privacy-denylist.txt", 0, "禁止語の一覧がありません")
            return None
    if d.empty():
        rep.hit("denylist", 0, "禁止語の一覧がありません（中身が空）")
        return None
    return d


# ---------- 見本との一致（ローカルだけ） ----------

class Fixtures:
    def __init__(self, dirs: list[Path]):
        self.hashes: set[str] = set()
        self.names: set[str] = set()
        for d in dirs:
            if not d.is_dir():
                continue
            for p in d.rglob("*"):
                if p.is_file() and p.name != ".DS_Store":
                    self.names.add(p.name.casefold())
                    h = hashlib.sha256()
                    with open(p, "rb") as f:
                        for chunk in iter(lambda: f.read(1 << 20), b""):
                            h.update(chunk)
                    self.hashes.add(h.hexdigest())

    def empty(self) -> bool:
        return not self.hashes


# ---------- ファイル1つの検査 ----------

def is_text(data: bytes) -> bool:
    return b"\x00" not in data[:8192]


def check_home(where: str, text: str, cfg: Config, rep: Report, line_of=None):
    for kind, rx in HOME_RES:
        for m in rx.finditer(text):
            name = m.group(1).strip()
            if (kind, name) in cfg.home_allow or (kind, name.lower()) in cfg.home_allow:
                continue
            line = line_of(m.start()) if line_of else text.count("\n", 0, m.start()) + 1
            rep.hit(where, line, "ホームのパス")


def email_ok(addr: str, cfg: Config) -> bool:
    a = addr.lower()
    return a in cfg.email_exact or any(a.endswith(s) for s in cfg.email_suffix)


def check_email(where: str, text: str, cfg: Config, rep: Report):
    for m in EMAIL_RE.finditer(text):
        if not email_ok(m.group(0), cfg):
            rep.hit(where, text.count("\n", 0, m.start()) + 1, "許可されていないメールアドレス")


AUTHOR_TAGS = [
    ("docProps/core.xml", r"<dc:creator>(.*?)</dc:creator>"),
    ("docProps/core.xml", r"<cp:lastModifiedBy>(.*?)</cp:lastModifiedBy>"),
    ("docProps/app.xml", r"<Company>(.*?)</Company>"),
    ("docProps/app.xml", r"<Manager>(.*?)</Manager>"),
]
AUTHOR_PARTS = [
    (re.compile(r"ppt/commentAuthors\.xml$"), re.compile(r'\bname="([^"]*)"')),
    (re.compile(r"ppt/authors\.xml$"), re.compile(r'\bname="([^"]*)"')),
    (re.compile(r"xl/comments[^/]*\.xml$"), re.compile(r"<author>(.*?)</author>", re.S)),
    (re.compile(r"xl/persons/[^/]*\.xml$"), re.compile(r'\bdisplayName="([^"]*)"')),
    (re.compile(r"word/comments\.xml$"), re.compile(r'\bw:author="([^"]*)"')),
    (re.compile(r"word/people\.xml$"), re.compile(r'\bw:author="([^"]*)"')),
]


def xml_unescape(s: str) -> str:
    return (s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", '"')
             .replace("&apos;", "'").replace("&amp;", "&")).strip()


def zip_members(data: bytes, where: str, rep: Report):
    """(名前, 中身) を上限つきで返す。読めない zip は規則違反として報告する。"""
    try:
        zf = zipfile.ZipFile(io.BytesIO(data))
    except (zipfile.BadZipFile, ValueError):
        if data[:2] == b"PK":
            rep.hit(where, 0, "zip を開けない（中を検査できない）")
        return
    total = 0
    with zf:
        for info in zf.infolist():
            if info.is_dir():
                continue
            if info.file_size > ZIP_MEMBER_MAX or total + info.file_size > ZIP_TOTAL_MAX:
                rep.hit(f"{where}!{info.filename}", 0, "zip の部品が大きすぎて検査できない")
                continue
            try:
                body = zf.read(info)
            except Exception:  # 壊れた部品・暗号化など
                rep.hit(f"{where}!{info.filename}", 0, "zip の部品を読めない")
                continue
            total += len(body)
            yield info.filename, body


def check_file(path: str, data: bytes, cfg: Config, rep: Report, deny: Denylist | None,
               fx: Fixtures | None):
    p = PurePosixPath(path)
    name = p.name.lower()
    ext = p.suffix.lower()
    parts = [x.lower() for x in p.parts[:-1]]

    # 1. 置いてはいけないファイル
    if (name in BANNED_NAMES or name.startswith("._") or name.startswith(".env")
            or ext in (".pem", ".key") or any(d in BANNED_DIRS for d in parts)):
        rep.hit(path, 0, "置いてはいけないファイル")

    # 2. 大きいファイル
    if len(data) > cfg.max_bytes and path not in cfg.large_allow:
        rep.hit(path, 0, "1 MiB を超えるファイル")

    # 3. Office・PDF の置き場所
    if ext in OFFICE_EXTS and not any(path.startswith(d) for d in cfg.office_dirs):
        rep.hit(path, 0, "Office・PDF・CSV は tests/fixtures/ の下だけ")

    # 5. 位置情報が入りうる画像
    if ext in PHOTO_EXTS:
        rep.hit(path, 0, "JPEG・HEIC・TIFF は置かない")

    # 9. 見本との一致
    if fx is not None:
        if hashlib.sha256(data).hexdigest() in fx.hashes:
            rep.hit(path, 0, "見本と同じ中身")
        elif p.name.casefold() in fx.names and path not in cfg.fixture_name_allow:
            rep.hit(path, 0, "見本と同じファイル名")

    # 8. ファイル名の禁止語
    if deny is not None:
        for n in deny.find_text(path):
            rep.hit(path, 0, f"ファイル名に禁止語（denylist {n} 行目）")

    # 6・7. テキストの中のホームのパスとメール
    if is_text(data):
        text = data.decode("utf-8", errors="replace")
        check_home(path, text, cfg, rep)
        check_email(path, text, cfg, rep)

    # 8. 中身の禁止語（UTF-8・UTF-16LE）
    if deny is not None:
        for n, line in deny.find(data):
            rep.hit(path, line, f"禁止語（denylist {n} 行目）")

    # zip の中（4. 作者欄、8. 禁止語）
    if data[:4] == b"PK\x03\x04" or ext in ZIP_OFFICE_EXTS:
        for mname, body in zip_members(data, path, rep):
            where = f"{path}!{mname}"
            if ext in ZIP_OFFICE_EXTS or mname.startswith(("docProps/", "ppt/", "xl/", "word/")):
                check_authors(where, mname, body, cfg, rep)
            if deny is not None:
                for n, line in deny.find(body):
                    rep.hit(where, line, f"禁止語（denylist {n} 行目）")


def check_authors(where: str, mname: str, body: bytes, cfg: Config, rep: Report):
    text = body.decode("utf-8", errors="replace")
    pats = [re.compile(rx, re.S) for part, rx in AUTHOR_TAGS if mname == part]
    pats += [rx for part_rx, rx in AUTHOR_PARTS if part_rx.search(mname)]
    for rx in pats:
        for m in rx.finditer(text):
            if xml_unescape(m.group(1)).casefold() not in cfg.authors_allow:
                rep.hit(where, text.count("\n", 0, m.start()) + 1, "Office の作者欄が許可リストにない")


# ---------- git ----------

def git(*args: str, input: bytes | None = None) -> bytes:
    r = subprocess.run(["git", *args], cwd=REPO, input=input, capture_output=True)
    if r.returncode != 0:
        raise RuntimeError(f"git {args[0]} が失敗しました")
    return r.stdout


def read_blobs(entries: list[tuple[str, str]]):
    """(path, sha) を cat-file --batch で読む。"""
    if not entries:
        return
    proc = subprocess.Popen(["git", "cat-file", "--batch"], cwd=REPO, stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE)
    assert proc.stdin and proc.stdout
    for path, sha in entries:
        proc.stdin.write(sha.encode() + b"\n")
        proc.stdin.flush()
        header = proc.stdout.readline().split()
        if len(header) < 3 or header[1] == b"missing":
            continue
        size = int(header[2])
        data = proc.stdout.read(size)
        proc.stdout.read(1)
        yield path, data
    proc.stdin.close()
    proc.wait()


def index_entries() -> list[tuple[str, str]]:
    out = []
    for rec in git("ls-files", "-s", "-z").split(b"\0"):
        if not rec:
            continue
        meta, path = rec.split(b"\t", 1)
        mode, sha, _stage = meta.split()
        if mode == b"160000":  # サブモジュール
            continue
        out.append((path.decode("utf-8", errors="replace"), sha.decode()))
    return out


def fixtures_for_run(rep_note: list[str]) -> Fixtures | None:
    if os.environ.get("CI"):
        rep_note.append("見本との照合はローカルだけ（CI では飛ばします）")
        return None
    fx = Fixtures(FIXTURE_DIRS)
    return None if fx.empty() else fx


def run_tree() -> int:
    cfg = Config.load()
    rep = Report()
    notes: list[str] = []
    deny = load_denylist(rep)
    fx = fixtures_for_run(notes)
    for path, data in read_blobs(index_entries()):
        check_file(path, data, cfg, rep, deny, fx)
    return finish(rep, notes, "--tree")


def commits_in_range(remote: str, local: str) -> list[str]:
    if local == ZERO:
        return []
    if remote == ZERO:
        out = git("rev-list", local, "--not", "--remotes")
    else:
        out = git("rev-list", f"{remote}..{local}")
    return [c for c in out.decode().split() if c]


def check_commit_meta(c: str, cfg: Config, rep: Report, deny: Denylist | None):
    fmt = "%an%x00%ae%x00%cn%x00%ce%x00%B"
    an, ae, cn, ce, msg = git("show", "-s", f"--format={fmt}", c).decode("utf-8", "replace").split("\0", 4)
    where = f"commit {c[:12]}"
    for role, email in (("作者", ae), ("コミッター", ce)):
        e = email.lower()
        # GitHub のマージボタンで作るコミットはコミッターが noreply@github.com になる
        if not (e.endswith("@users.noreply.github.com") or (role == "コミッター" and e == "noreply@github.com")):
            rep.hit(where, 0, f"{role}のメールが noreply ではない")
    if deny is not None:
        for n in deny.find_text(an + "\n" + cn):
            rep.hit(where, 0, f"作者名に禁止語（denylist {n} 行目）")
        for n in deny.find_text(msg):
            rep.hit(where, 0, f"コミットメッセージに禁止語（denylist {n} 行目）")
    check_home(where + " メッセージ", msg, cfg, rep)
    check_email(where + " メッセージ", msg, cfg, rep)


def changed_entries(c: str) -> list[tuple[str, str]]:
    out = git("diff-tree", "-r", "--root", "--no-commit-id", "-z", "--diff-filter=AMCRT", c)
    toks = out.split(b"\0")
    res = []
    i = 0
    while i < len(toks) - 1:
        meta = toks[i].split()
        if not meta or not meta[0].startswith(b":"):
            i += 1
            continue
        status = meta[4][:1]
        if status in (b"R", b"C"):
            path = toks[i + 2]
            i += 3
        else:
            path = toks[i + 1]
            i += 2
        if meta[1] == b"160000":
            continue
        res.append((path.decode("utf-8", "replace"), meta[3].decode()))
    return res


def run_push(remote: str, local: str) -> int:
    cfg = Config.load()
    rep = Report()
    notes: list[str] = []
    deny = load_denylist(rep)
    fx = fixtures_for_run(notes)
    commits = commits_in_range(remote, local)
    for c in commits:
        check_commit_meta(c, cfg, rep, deny)
        for path, data in read_blobs(changed_entries(c)):
            check_file_in_commit(c, path, data, cfg, rep, deny, fx)
    notes.append(f"コミット {len(commits)} 件を検査")
    return finish(rep, notes, "--push")


def check_file_in_commit(c, path, data, cfg, rep, deny, fx):
    sub = Report()
    check_file(path, data, cfg, sub, deny, fx)
    for line in sub.lines:
        rep.lines.append(f"{line}（commit {c[:12]}）")


def finish(rep: Report, notes: list[str], mode: str) -> int:
    for n in notes:
        print(n)
    if rep.failed:
        for line in rep.lines:
            print(line)
        print(f"privacy_check {mode}: 不合格（{len(rep.lines)} 件）")
        return 1
    print(f"privacy_check {mode}: 合格")
    return 0


# ---------- 自己テスト ----------

def make_zip(parts: dict[str, str]) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as zf:
        for k, v in parts.items():
            zf.writestr(k, v)
    return buf.getvalue()


def self_test() -> int:
    cfg = Config.load()
    deny = Denylist.parse("# 例\nzzSecretWordzz\n\n秘密の語")
    tmp = tempfile.TemporaryDirectory()
    fxdir = Path(tmp.name)
    (fxdir / "real_sample.pptx").write_bytes(b"fixture-bytes-123")
    fx = Fixtures([fxdir])
    core = ('<cp:coreProperties><dc:creator>{}</dc:creator>'
            '<cp:lastModifiedBy>openpyxl</cp:lastModifiedBy></cp:coreProperties>')
    cases: list[tuple[str, str, bytes, bool]] = [
        # (説明, パス, 中身, 当たるべきか)
        ("DS_Store", "docs/.DS_Store", b"x", True),
        ("AppleDouble", "src/._main.rs", b"x", True),
        (".env", ".env.local", b"A=1", True),
        ("鍵", "certs/server.key", b"x", True),
        ("target の中", "target/debug/x.txt", b"x", True),
        ("普通の rs", "crates/a/src/lib.rs", b"fn main() {}\n", False),
        ("大きいファイル", "assets/big.bin", b"\0" * (cfg.max_bytes + 1), True),
        ("許可した大きいフォント", "assets/fonts/NotoSansJP-wght.ttf", b"\0" * (cfg.max_bytes + 1), False),
        ("直下の pptx", "deck.pptx", make_zip({"docProps/core.xml": core.format("python-pptx")}), True),
        ("見本の場所の pptx", "tests/fixtures/a.pptx", make_zip({"docProps/core.xml": core.format("python-pptx")}), False),
        ("直下の csv", "data.csv", b"a,b\n", True),
        ("本名の作者", "tests/fixtures/b.pptx", make_zip({"docProps/core.xml": core.format("Taro Real")}), True),
        ("コメントの作者", "tests/fixtures/c.xlsx",
         make_zip({"xl/comments1.xml": "<comments><authors><author>Real Person</author></authors></comments>"}), True),
        ("新しいコメントの作者", "tests/fixtures/d.pptx",
         make_zip({"ppt/authors.xml": '<p188:authorLst><p188:author name="Bob"/></p188:authorLst>'}), False),
        ("JPEG", "assets/photo.jpg", b"\xff\xd8\xff", True),
        ("PNG", "assets/icon.png", b"\x89PNG\r\n", False),
        ("Mac のホーム", "docs/a.md", b"see /Us" b"ers/someone/Desktop/x\n", True),
        ("Claude の一時フォルダ", "docs/a.md", b"/private/tmp/claude-501/-Us" b"ers-someone-Desktop-x/\n", True),
        ("Windows のホーム", "src/a.rs", b'let p = "C:\\\\Us' b'ers\\\\someone\\\\x";\n', True),
        ("許可したホーム", "src/a.rs", b'"/Users/a/x" "C:\\\\Users\\\\a\\\\x" /home/runner/work\n', False),
        ("~ の書き方", "docs/a.md", b"~/forma-fixtures/\n", False),
        ("メール", "docs/a.md", b"mail me: someone@" b"gmail.com\n", True),
        ("許可したメール", "docs/a.md",
         b"a@example.com b@example.invalid c@host.test 1+x@users.noreply.github.com noreply@anthropic.com\n", False),
        ("禁止語（UTF-8・大小無視）", "docs/a.md", b"hello ZZSECRETWORDZZ\n", True),
        ("禁止語（日本語）", "docs/a.md", "これは秘密の語です\n".encode(), True),
        ("禁止語（UTF-16LE）", "tests/fixtures/x.bin", "\ufeffzzsecretwordzz".encode("utf-16-le"), True),
        ("禁止語（zip の中）", "tests/fixtures/e.docx",
         make_zip({"word/document.xml": "<w:t>zzSecretWordzz</w:t>"}), True),
        ("禁止語（ファイル名）", "docs/zzsecretwordzz.md", b"x\n", True),
        ("見本と同じ中身", "tests/fixtures/other.bin", b"fixture-bytes-123", True),
        ("見本と同じ名前", "tests/fixtures/real_sample.pptx", make_zip({"a": "b"}), True),
        ("壊れた zip", "tests/fixtures/broken.pptx", b"PK\x03\x04garbage", True),
    ]
    bad = 0
    for desc, path, data, expect in cases:
        rep = Report()
        check_file(path, data, cfg, rep, deny, fx)
        if rep.failed != expect:
            bad += 1
            print(f"自己テスト失敗: {desc}（期待 {'当たる' if expect else '当たらない'}）")
    # 禁止語の一覧が無いとき・空のときは落とす
    saved = {k: os.environ.get(k) for k in ("PPEW_PRIVACY_DENYLIST", "CI")}
    try:
        os.environ["CI"] = "true"
        os.environ["PPEW_PRIVACY_DENYLIST"] = ""
        rep = Report()
        if load_denylist(rep) is not None or not rep.failed:
            bad += 1
            print("自己テスト失敗: CI で禁止語の一覧が空なのに落ちない")
        os.environ["PPEW_PRIVACY_DENYLIST"] = "# コメントだけ\n\n"
        rep = Report()
        if load_denylist(rep) is not None or not rep.failed:
            bad += 1
            print("自己テスト失敗: 禁止語の一覧が実質空なのに落ちない")
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    # 当たった文字列を出さない
    rep = Report()
    check_file("docs/a.md", b"zzSecretWordzz someone@" b"gmail.com /Us" b"ers/someone/\n", cfg, rep, deny, None)
    if any(s in line for line in rep.lines for s in ("zzSecret", "someone")):
        bad += 1
        print("自己テスト失敗: 出力に当たった文字列が出ている")
    tmp.cleanup()
    total = len(cases) + 3
    if bad:
        print(f"privacy_check --self-test: 不合格（{bad} / {total}）")
        return 1
    print(f"privacy_check --self-test: 合格（{total} 件）")
    return 0


def main(argv: list[str]) -> int:
    # Windows の CI の画面は cp1252 で、日本語を出すと落ちるため
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")
    try:
        if argv == ["--tree"]:
            return run_tree()
        if len(argv) == 3 and argv[0] == "--push":
            return run_push(argv[1], argv[2])
        if argv == ["--self-test"]:
            return self_test()
    except RuntimeError as e:
        print(f"privacy_check: {e}")
        return 1
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

r"""Makes what phai-sql.monrak.net's PHS site is built from but git does not keep (site/.gitignore):

  1. the SQL guide's pages (docs/learn, built by `cargo run --release --example learn`) as `.phs`
     pages: docs/learn/th/X.html -> pages/learn/th/X.phs, served at /learn/th/X (no .html); every
     link in them made absolute and without .html; learn.css, learn.js, mark.svg and
     src/practice.sql into public/learn/;
  2. a check that public/files/ holds the release src/release.rs offers, byte for byte (SHA-256).

    python site/build.py             # then: phs dev (in site/), or sh site/deploy.sh
    python site/build.py --release   # first: a new release from dist/ into public/files/ and src/release.rs

--release makes the Windows zip from dist/phai-sql-preview-windows (phai-sql-server.exe, built with
`cargo build --release --bin phai-sql-server`, and packaging/windows/อ่านก่อน.txt) and takes the Linux
tar.gz files dist/phai-sql-<version>-linux-x86_64.tar.gz and -linux-aarch64.tar.gz (from
`bash packaging/linux/make.sh` and `bash packaging/linux/make.sh aarch64`) when they are there. Older
releases' files stay in public/files/, so their addresses keep working. When public/files/ is empty
(a new checkout), the files the site offers are on the server: copy them from
/www/wwwroot/phai-sql.monrak.net/files (before 2026-12-18) or from the live site's /files/.
"""

import hashlib
import re
import shutil
import sys
import zipfile
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
LEARN = ROOT / "docs" / "learn"
FILES = HERE / "public" / "files"
PREVIEW = ROOT / "dist" / "phai-sql-preview-windows"

# a link inside a lesson: ../learn.css, ../en/02-select.html#x, 03-where.html, index.html
LINK = re.compile(r'(href|src)="([^"]*)"')
NAME = re.compile(r"^[a-z0-9-]+$")


def page_link(lang, target):
    """Where a lesson's link goes on the PHS site, or None for one left as it is (another site, #x)."""
    if target.startswith(("http://", "https://", "mailto:", "#", "/")):
        return None
    path, frag = (target.split("#", 1) + [""])[:2]
    frag = "#" + frag if frag else ""
    if path in ("../learn.css", "../learn.js", "../mark.svg"):
        return '<?= BUILD.asset("/learn/' + path[3:] + '") ?>'
    if path.startswith("../src/"):
        return "/learn/" + path[3:] + frag
    to_lang = lang
    if path.startswith("../th/") or path.startswith("../en/"):
        to_lang, path = path[3:5], path[6:]
    if path.endswith(".html") and NAME.match(path[:-5]):
        name = path[:-5]
        return (f"/learn/{to_lang}" if name == "index" else f"/learn/{to_lang}/{name}") + frag
    raise SystemExit(f"a link build.py does not know in a {lang} lesson: {target}")


def lessons():
    """docs/learn's pages as pages/learn/{th,en}/*.phs, and its files into public/learn/."""
    count = 0
    for lang in ("th", "en"):
        src, out = LEARN / lang, HERE / "pages" / "learn" / lang
        if out.exists():
            shutil.rmtree(out)
        out.mkdir(parents=True)
        for f in sorted(src.glob("*.html")):
            html = f.read_text(encoding="utf-8")
            if "<?" in html:
                raise SystemExit(f"{f}: '<?' would be read as PHS's tag: write it as &lt;? in the guide")
            html = LINK.sub(lambda m: f'{m.group(1)}="{page_link(lang, m.group(2)) or m.group(2)}"', html)
            head = f"<?# Written by site/build.py from docs/learn/{lang}/{f.name}: change the guide (docs/learn/src), not this. ?>\n"
            (out / (f.stem + ".phs")).write_text(head + html, encoding="utf-8", newline="\n")
            count += 1
    pub = HERE / "public" / "learn"
    if pub.exists():
        shutil.rmtree(pub)
    (pub / "src").mkdir(parents=True)
    for f in ("learn.css", "learn.js", "mark.svg"):
        shutil.copy2(LEARN / f, pub / f)
    shutil.copy2(LEARN / "src" / "practice.sql", pub / "src" / "practice.sql")
    print(f"lessons: {count} pages into pages/learn/, their files into public/learn/")


def offered():
    """The files src/release.rs offers: (name, size, sha256)."""
    rs = (HERE / "src" / "release.rs").read_text(encoding="utf-8")
    return re.findall(r'file: "([^"]+)", size: (\d+), sha256: "([0-9a-f]{64})"', rs)


def check_files():
    bad = []
    for name, size, sha in offered():
        p = FILES / name
        if not p.exists():
            bad.append(f"{name}: not in public/files/")
        elif p.stat().st_size != int(size) or hashlib.sha256(p.read_bytes()).hexdigest() != sha:
            bad.append(f"{name}: not the file src/release.rs describes")
    if bad:
        raise SystemExit("public/files/:\n  " + "\n  ".join(bad) + "\n(see build.py's head for where they are)")
    print(f"files: {len(offered())} offered, each as src/release.rs says")


def version():
    m = re.search(r'^version\s*=\s*"([^"]+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)
    return m.group(1)


def new_release():
    v = version()
    exe = PREVIEW / "phai-sql-server.exe"
    if not exe.exists():
        sys.exit(f"no {exe}: build the server and put it there first")
    FILES.mkdir(parents=True, exist_ok=True)

    def entry(p):
        data = p.read_bytes()
        return f'File {{ file: "{p.name}", size: {len(data)}, sha256: "{hashlib.sha256(data).hexdigest()}" }}'

    name = f"phai-sql-{v}-windows-x64.zip"
    zpath = FILES / name
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for p in sorted(PREVIEW.iterdir()):
            z.write(p, f"phai-sql-{v}/{p.name}")
    linux = {}
    for key, arch in (("linux", "x86_64"), ("linux_arm64", "aarch64")):
        t = ROOT / "dist" / f"phai-sql-{v}-linux-{arch}.tar.gz"
        if t.exists():
            shutil.copy2(t, FILES / t.name)
            linux[key] = f"Some({entry(FILES / t.name)})"
        else:
            linux[key] = "None"
    date = datetime.fromtimestamp(exe.stat().st_mtime).strftime("%Y-%m-%d")
    rs = (HERE / "src" / "release.rs").read_text(encoding="utf-8")
    body = (
        "pub const RELEASE: Release = Release {\n"
        f'    version: "{v}",\n    date: "{date}",\n    preview: true,\n'
        f"    windows: {entry(zpath)},\n    linux: {linux['linux']},\n    linux_arm64: {linux['linux_arm64']},\n}};\n"
    )
    rs = re.sub(r"pub const RELEASE: Release = Release \{.*?\n\};\n", lambda _: body, rs, flags=re.S)
    rs = re.sub(r"^// The release that is live:.*$", f"// The release that is live: {v}, made on {date}.", rs, flags=re.M)
    (HERE / "src" / "release.rs").write_text(rs, encoding="utf-8", newline="\n")
    print(f"release {v}: {name} and src/release.rs written")


def main():
    if "--release" in sys.argv:
        new_release()
    lessons()
    check_files()


if __name__ == "__main__":
    main()

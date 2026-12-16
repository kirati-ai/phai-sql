r"""Builds phai-sql.monrak.net into target/site: this folder, the SQL guide (docs/learn) under
learn/, the Windows server as a zip under files/, and release.json describing it (version, file,
size, SHA-256, date).

    python site/build.py            # then: bash site/deploy.sh
    python site/build.py --serve    # and preview it on http://localhost:8792/
    python site/build.py --local    # and copy it to D:\DesktopServer\www\phai-sql for the owner
                                    # to look at (http://localhost/phai-sql/) before it goes up

The zip is made from dist/phai-sql-preview-windows (phai-sql-server.exe, built with
`cargo build --release --bin phai-sql-server`, and packaging/windows/อ่านก่อน.txt). The Linux
tar.gz files are dist/phai-sql-<version>-linux-x86_64.tar.gz and -linux-aarch64.tar.gz, from
`bash packaging/linux/make.sh` and `bash packaging/linux/make.sh aarch64`. Build the guide first with
`cargo run --release --example learn`. Uploading keeps the server's storage/ folder (the download
and visitor counts).
"""

import hashlib
import json
import re
import shutil
import subprocess
import sys
import zipfile
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
OUT = ROOT / "target" / "site"
SKIP = {"build.py", "router.php", "deploy.sh", "storage", "__pycache__"}
PREVIEW = ROOT / "dist" / "phai-sql-preview-windows"


def version():
    m = re.search(r'^version\s*=\s*"([^"]+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)
    return m.group(1)


def main():
    v = version()
    exe = PREVIEW / "phai-sql-server.exe"
    if not exe.exists():
        sys.exit(f"no {exe}: build the server and put it there first")
    if OUT.exists():
        shutil.rmtree(OUT)
    OUT.mkdir(parents=True)
    for p in HERE.iterdir():
        if p.name in SKIP:
            continue
        if p.is_dir():
            shutil.copytree(p, OUT / p.name)
        else:
            shutil.copy2(p, OUT / p.name)

    learn = ROOT / "docs" / "learn"
    shutil.copytree(learn / "th", OUT / "learn" / "th")
    shutil.copytree(learn / "en", OUT / "learn" / "en")
    for f in ("index.html", "learn.css", "learn.js", "mark.svg"):
        shutil.copy2(learn / f, OUT / "learn" / f)
    (OUT / "learn" / "src").mkdir()
    shutil.copy2(learn / "src" / "practice.sql", OUT / "learn" / "src" / "practice.sql")

    name = f"phai-sql-{v}-windows-x64.zip"
    (OUT / "files").mkdir()
    zpath = OUT / "files" / name
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for p in sorted(PREVIEW.iterdir()):
            z.write(p, f"phai-sql-{v}/{p.name}")
    data = zpath.read_bytes()
    release = {
        "version": v,
        "file": name,
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "date": datetime.fromtimestamp(exe.stat().st_mtime).strftime("%Y-%m-%d"),
        "preview": True,
    }
    # The Linux server, made by packaging/linux/make.sh, beside it when it is there.
    for key, arch in (("linux", "x86_64"), ("linux_arm64", "aarch64")):
        linux = ROOT / "dist" / f"phai-sql-{v}-linux-{arch}.tar.gz"
        if linux.exists():
            ldata = linux.read_bytes()
            shutil.copy2(linux, OUT / "files" / linux.name)
            release[key] = {"file": linux.name, "size": len(ldata), "sha256": hashlib.sha256(ldata).hexdigest()}
            print(f"  and {linux.name}, {len(ldata)} bytes, sha256 {release[key]['sha256']}")
    (OUT / "release.json").write_text(json.dumps(release, indent=2), encoding="utf-8")
    print(f"built {OUT}: {name}, {len(data)} bytes, sha256 {release['sha256']}")
    if "--local" in sys.argv:
        local = Path(r"D:\DesktopServer\www\phai-sql")
        if local.exists():
            for p in local.iterdir():
                if p.name != "storage":
                    shutil.rmtree(p) if p.is_dir() else p.unlink()
        shutil.copytree(OUT, local, dirs_exist_ok=True)
        print(f"copied to {local}: http://localhost/phai-sql/")
    if "--serve" in sys.argv:
        php = shutil.which("php") or r"D:\DesktopServer\php82\php.exe"
        subprocess.run([php, "-S", "localhost:8792", "-t", str(OUT), str(HERE / "router.php")])


if __name__ == "__main__":
    main()

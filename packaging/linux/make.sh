#!/usr/bin/env bash
# Makes the Linux release of Phai SQL Server: dist/phai-sql-<version>-linux-<arch>.tar.gz, one
# static program (musl: any Linux of that processor, glibc or not) with its installer, services and readme.
#   bash packaging/linux/make.sh            # x86_64 (PCs, most servers)
#   bash packaging/linux/make.sh aarch64    # 64-bit ARM (Raspberry Pi 4/5, ARM servers)
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
v=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
arch=${1:-x86_64}
case $arch in x86_64|aarch64) ;; *) echo "arch is x86_64 or aarch64, not $arch" >&2; exit 2;; esac
target=$arch-unknown-linux-musl
linker_var=CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_LINKER
# rust-lld, which comes with Rust, links it: musl is built in (self-contained), nothing else needed.
env "$linker_var=rust-lld" \
    cargo build --release --offline --target $target --bin phai-sql-server
name=phai-sql-$v
stage=dist/linux-$arch/$name
rm -rf "dist/linux-$arch" && mkdir -p "$stage"
cp target/$target/release/phai-sql-server "$stage/"
cp packaging/linux/install.sh packaging/linux/phai-sql.service packaging/linux/phai-sql.initd \
   packaging/linux/phai-sql.conf "packaging/linux/อ่านก่อน.txt" "$stage/"
# Unix line ends for everything the shell or the init system reads.
for f in "$stage"/install.sh "$stage"/phai-sql.service "$stage"/phai-sql.initd "$stage"/phai-sql.conf "$stage"/อ่านก่อน.txt; do
    sed -i 's/\r$//' "$f"
done
(cd "$stage" && sha256sum phai-sql-server > SHA256SUMS.txt)
out=dist/$name-linux-$arch.tar.gz
# Owner root, and the modes a unix user expects (made on Windows, the files carry none).
python - "$stage" "$out" <<'PY'
import os, sys, tarfile
stage, out = sys.argv[1], sys.argv[2]
base = os.path.basename(stage)
exe = {"phai-sql-server", "install.sh", "phai-sql.initd"}
def fix(t):
    t.uid = t.gid = 0
    t.uname = t.gname = "root"
    t.mode = 0o755 if t.isdir() or os.path.basename(t.name) in exe else 0o644
    return t
with tarfile.open(out, "w:gz") as tf:
    tf.add(stage, arcname=base, filter=fix)
PY
sha256sum "$out"
ls -l "$out"

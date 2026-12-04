#!/usr/bin/env bash
# Makes the Linux release of Phai SQL Server: dist/phai-sql-<version>-linux-x86_64.tar.gz, one
# static program (musl) with its installer, services and readme.
#   bash packaging/linux/make.sh
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
v=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
target=x86_64-unknown-linux-musl
# rust-lld, which comes with Rust, links it: musl is built in (self-contained), nothing else needed.
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
    cargo build --release --offline --target $target --bin phai-sql-server
name=phai-sql-$v
stage=dist/linux/$name
rm -rf dist/linux && mkdir -p "$stage"
cp target/$target/release/phai-sql-server "$stage/"
cp packaging/linux/install.sh packaging/linux/phai-sql.service packaging/linux/phai-sql.initd \
   packaging/linux/phai-sql.conf "packaging/linux/อ่านก่อน.txt" "$stage/"
# Unix line ends for everything the shell or the init system reads.
for f in "$stage"/install.sh "$stage"/phai-sql.service "$stage"/phai-sql.initd "$stage"/phai-sql.conf "$stage"/อ่านก่อน.txt; do
    sed -i 's/\r$//' "$f"
done
(cd "$stage" && sha256sum phai-sql-server > SHA256SUMS.txt)
out=dist/$name-linux-x86_64.tar.gz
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

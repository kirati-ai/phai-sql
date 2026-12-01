#!/bin/bash
cd /d/Project.Rust/phai-sql
L="${LOG_DIR:?set LOG_DIR to where the logs go}"
date > "$L/start.txt"; git log --oneline -1 >> "$L/start.txt"; git status --short >> "$L/start.txt"
E=target/release/examples
for r in 1 2 3; do echo "=== run $r $(date +%T)"; $E/bench_db.exe 10000000; done > "$L/read-10m.txt" 2>&1
for r in 1 2 3; do
  echo "=== sqlite run $r $(date +%T)"; $E/bench_write.exe 10000000 --only sqlite
  echo "=== ours run $r $(date +%T)"; $E/bench_write.exe 10000000 --only ours
done > "$L/write-10m.txt" 2>&1
for r in 1 2 3; do echo "=== run $r $(date +%T)"; BENCH_DIR="$L/server" bash docs/bench-mysql/run.sh; done > "$L/server-mysql.txt" 2>&1
date > "$L/end.txt"

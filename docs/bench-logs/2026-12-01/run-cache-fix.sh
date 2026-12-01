#!/bin/bash
# Old (9b863f1) and new (dirty pages counted inside the cache) alternating.
cd "$(dirname "$0")"
date
for i in 1 2 3 4 5; do
  for b in before after; do
    echo "=== $b 3M rollback run $i $(date +%T)"
    ./$b.exe 3000000 --only ours 2>&1 | grep -E "peak memory|rows,"
  done
done
for i in 1 2 3; do
  for b in before after; do
    echo "=== $b 3M WAL run $i $(date +%T)"
    ./$b.exe 3000000 --wal --only ours 2>&1 | grep -E "peak memory|rows,"
  done
done
echo "=== sqlite 3M rollback $(date +%T)"
./after.exe 3000000 --only sqlite 2>&1 | grep -E "peak memory|rows,"
for i in 1 2; do
  for b in before after; do
    echo "=== $b 10M rollback run $i $(date +%T)"
    ./$b.exe 10000000 --only ours 2>&1 | grep -E "peak memory|rows,"
  done
done
echo "=== sqlite 10M rollback $(date +%T)"
./after.exe 10000000 --only sqlite 2>&1 | grep -E "peak memory|rows,"
date

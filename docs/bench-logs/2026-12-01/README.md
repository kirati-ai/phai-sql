# Raw logs of the 2026-12-01 benchmarks (equal terms)

The numbers in docs/facts.md, "รอบ 2026-12-01: ตั้งค่าให้เท่ากันทุกตัว", come from these files.
main at b050926, with the bench edits of the same commit (SQLite's cache set to 8,000 KiB, MySQL's
buffer pool from MYSQL_POOL, binary log off, a fresh data folder each run).

| file | what |
|---|---|
| start.txt, end.txt | when the Windows embedded runs began and ended, the commit and the working tree |
| run-all.sh | the runner for the three Windows parts (reads, writes, and the first server run) |
| read-10m.txt | `bench_db 10000000`, 3 runs (SQLite with an 8,000 KiB cache) |
| write-temp.txt | ours alone at temp_memory 64 MB and 8 MB, 3 pairs (no difference) |
| write-heap.txt | ours alone with the Rust heap counter, at 10, 1 and 3 million rows |
| write-journal-fix.txt, write-journal-fix-3m.txt | ours before (36b91b5) and after the chunked journal, alternating: 3 runs at 10M rows, 5 pairs at 3M |
| write-cache-fix.txt (run-cache-fix.sh) | ours before (9b863f1) and after counting dirty pages inside the cache, alternating: 5 pairs at 3M rollback, 3 pairs at 3M WAL, 2 pairs at 10M, and SQLite alone at 3M and 10M |
| write-cache-fix-wal-3m.txt, write-cache-fix-wal-1m.txt | the same two builds in WAL mode: 5 more pairs at 3M (the new one first), 10 pairs at 1M (the order alternating) |
| write-10m.txt | `bench_write 10000000 --only sqlite` / `--only ours`, 3 pairs |
| server-mysql-fresh.txt | PhaiSQL Server against MySQL 8.0.27, a fresh data folder each run, pool 8M ×3 then 128M ×3 (server2-start/end.txt, mysqld.log of the last run) |
| server-mysql-reused-data.txt | the first server run, MySQL's data folder reused across runs: not used |
| vm_bench_eq.sh | the Linux VM script (PhaiSQL Server and a MariaDB instance of its own) |
| vm-maria-8m-fresh.txt, vm-maria-128m.txt | the VM runs, a fresh MariaDB data folder each round |
| vm-maria-reused-data.txt | the first VM run, MariaDB's data folder reused across rounds: not used |

`bench-123` in the logs is the throwaway password the benchmark sets on its own scratch servers.

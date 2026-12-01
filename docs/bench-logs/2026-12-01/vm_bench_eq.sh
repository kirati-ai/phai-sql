#!/bin/sh
# vm_bench_eq.sh <rounds>: PhaiSQL Server and a MariaDB instance of its own (its own data folder and
# socket; the VM's MariaDB and its config are not touched), on the same terms: an 8 MB cache
# (phai-sql's 2,000 pages of 4 KB; innodb_buffer_pool_size=8M), every commit flushed
# (innodb_flush_log_at_trx_commit=1, the default), no binary log (MariaDB's default), both reached by
# a unix socket, the same PHP mysqli work (bench.php), alternating.
B=/root/phaibench
cd $B || exit 1
BIN=$B/phai-sql-server
chmod +x $BIN
hwm() { grep VmHWM /proc/$1/status | awk '{printf "%.1f MB", $2/1024}'; }
echo "== $(cat /etc/alpine-release) $(uname -r), $(nproc) CPU, PHP $(php -r 'echo PHP_VERSION;'), $($BIN --version), $(mariadbd --version | sed 's/.*Ver \([^ ]*\).*/MariaDB \1/')"
POOL=${2:-8M}
echo "MariaDB buffer pool $POOL, a fresh data folder each round"
for r in $(seq 1 ${1:-3}); do
  echo "=== round $r PhaiSQL Server, unix socket"
  rm -rf $B/data && mkdir -p $B/data
  PHAI_PASSWORD=bench-123 $BIN $B/data --set-password admin --role owner >/dev/null
  $BIN $B/data --listen 127.0.0.1:3311 --socket $B/phai.sock > $B/phai.log 2>&1 &
  PID=$!; sleep 1
  BENCH_HOST=localhost BENCH_SOCKET=$B/phai.sock php $B/bench.php 0 admin bench-123
  echo "peak memory: $(hwm $PID)"; kill $PID; wait $PID 2>/dev/null; rm -f $B/phai.sock

  echo "=== round $r MariaDB (own instance), unix socket"
  rm -rf $B/mdata && mkdir -p $B/mdata
  mariadb-install-db --no-defaults --user=root --datadir=$B/mdata --auth-root-authentication-method=normal > $B/minit.log 2>&1 || { echo "install-db failed"; cat $B/minit.log; exit 1; }
  mariadbd --no-defaults --user=root --datadir=$B/mdata --socket=$B/maria.sock --skip-networking \
    --innodb-buffer-pool-size=$POOL --pid-file=$B/maria.pid > $B/maria.log 2>&1 &
  MPID=$!
  for i in $(seq 1 60); do mariadb -S $B/maria.sock -u root -e "SELECT 1" >/dev/null 2>&1 && break; sleep 1; done
  mariadb -S $B/maria.sock -u root -e "CREATE USER IF NOT EXISTS 'bench'@'localhost' IDENTIFIED BY 'bench-123'; GRANT ALL ON *.* TO 'bench'@'localhost';"
  mariadb -S $B/maria.sock -u root -N -e "SELECT @@innodb_buffer_pool_size/1048576, @@innodb_flush_log_at_trx_commit, @@log_bin" | awk '{print "buffer pool " $1 " MB, flush_log_at_trx_commit " $2 ", log_bin " $3}'
  BENCH_HOST=localhost BENCH_SOCKET=$B/maria.sock php $B/bench.php 0 bench bench-123
  echo "peak memory: $(hwm $MPID)"
  mariadb-admin -S $B/maria.sock -u root shutdown; wait $MPID 2>/dev/null
done
rm -rf $B/data $B/mdata
echo DONE

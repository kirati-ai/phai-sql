#!/bin/bash
# phai-sql-server against a MySQL 8.0 instance of its own (port 3310, data here; the owner's MySQL on
# 3306 is not touched). One server at a time; each one's peak working set read after its run.
H="$(cd "$(dirname "$0")" && pwd)"
B="${BENCH_DIR:-$H}"   # where the servers' data goes (BENCH_DIR, else beside this script)
MY=/d/DesktopServer/mysql80
PHP=/d/DesktopServer/php82/php.exe
PHAI=/d/Project.Rust/phai-sql/target/release/phai-sql-server.exe
peak() { powershell -NoProfile -Command "(Get-Process -Id $1).PeakWorkingSet64 / 1MB" | tr -d '\r'; }
winpid() { powershell -NoProfile -Command "(Get-Process $1 | Sort-Object StartTime | Select-Object -Last 1).Id" | tr -d '\r'; }

echo "== phai-sql-server ($(cd /d/Project.Rust/phai-sql && git log --oneline -1 | cut -c1-7))"
rm -rf "$B/phai"; mkdir -p "$B/phai"
PHAI_PASSWORD=bench-123 "$PHAI" "$(cygpath -w "$B/phai")" --set-password admin --role owner
"$PHAI" "$(cygpath -w "$B/phai")" --listen 127.0.0.1:3311 > "$B/phai.log" 2>&1 &
sleep 2
PID=$(winpid phai-sql-server)
"$PHP" -c /d/DesktopServer/php82/php.ini "$(cygpath -w "$H/bench.php")" 3311 admin bench-123
echo "peak memory: $(peak $PID) MB"
taskkill //PID $PID //F > /dev/null

echo "== MySQL 8.0"
if [ ! -d "$B/mydata" ]; then
  "$MY/bin/mysqld.exe" --no-defaults --initialize-insecure --basedir="$(cygpath -w $MY)" --datadir="$(cygpath -w "$B/mydata")" > "$B/myinit.log" 2>&1
fi
"$MY/bin/mysqld.exe" --no-defaults --basedir="$(cygpath -w $MY)" --datadir="$(cygpath -w "$B/mydata")" --port=3310 --mysqlx=OFF --console > "$B/mysqld.log" 2>&1 &
for i in $(seq 1 60); do "$MY/bin/mysqladmin.exe" --protocol=TCP -P 3310 -u root ping > /dev/null 2>&1 && break; sleep 1; done
"$MY/bin/mysql.exe" --protocol=TCP -P 3310 -u root -e "CREATE USER IF NOT EXISTS 'bench'@'%' IDENTIFIED WITH mysql_native_password BY 'bench-123'; GRANT ALL ON *.* TO 'bench'@'%';" 2>&1 | grep -v Warning
PID=$(powershell -NoProfile -Command "(Get-CimInstance Win32_Process -Filter \"Name='mysqld.exe'\" | Where-Object { \$_.CommandLine -like '*3310*' }).ProcessId" | tr -d '\r')
"$PHP" -c /d/DesktopServer/php82/php.ini "$(cygpath -w "$H/bench.php")" 3310 bench bench-123
echo "peak memory: $(peak $PID) MB"
"$MY/bin/mysqladmin.exe" --protocol=TCP -P 3310 -u root shutdown
echo DONE

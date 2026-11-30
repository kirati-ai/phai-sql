<?php
// The same work through PHP mysqli against a MySQL-speaking server: phai-sql-server or MySQL.
// php bench.php <port> <user> <password> [rows]   Prints one line per task, the best of 3 rounds.
// BENCH_HOST=localhost reaches the server by its unix socket (PHP's default one, or BENCH_SOCKET=<path>:
// phai-sql-server --socket <path>, a MariaDB with skip-networking).
mysqli_report(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT);
[$_, $port, $user, $pass] = $argv;
$rows = (int)($argv[4] ?? 100000);
$best = [];
for ($round = 0; $round < 3; $round++) {
    $m = new mysqli(getenv('BENCH_HOST') ?: '127.0.0.1', $user, $pass, '', (int)$port, getenv('BENCH_SOCKET') ?: null);
    // A new database each round (phai-sql-server has no DROP DATABASE yet).
    $db = 'bench_' . getmypid() . '_' . $round;
    $m->query("CREATE DATABASE $db");
    $m->select_db($db);
    $m->query('CREATE TABLE items(id INTEGER PRIMARY KEY, name VARCHAR(40), price DOUBLE, day VARCHAR(10))');
    $m->query('CREATE INDEX items_name ON items(name)');
    $t = [];
    $time = function ($k, $f) use (&$t) { $s = hrtime(true); $f(); $t[$k] = (hrtime(true) - $s) / 1e9; };

    $time('insert in one transaction', function () use ($m, $rows) {
        $m->begin_transaction();
        $st = $m->prepare('INSERT INTO items VALUES (?, ?, ?, ?)');
        for ($i = 1; $i <= $rows; $i++) {
            $name = 'item-' . (($i * 7919) % $rows);
            $price = ($i % 1000) / 10;
            $day = sprintf('2026-%02d-%02d', 1 + $i % 12, 1 + $i % 28);
            $st->bind_param('isds', $i, $name, $price, $day);
            $st->execute();
        }
        $m->commit();
    });
    $time('500 single-row commits', function () use ($m, $rows) {
        $st = $m->prepare('INSERT INTO items VALUES (?, ?, ?, ?)');
        for ($i = 1; $i <= 500; $i++) {
            $id = $rows + $i; $name = "new-$i"; $price = 1.5; $day = '2026-11-30';
            $st->bind_param('isds', $id, $name, $price, $day);
            $st->execute();
        }
    });
    $time('20,000 lookups by id', function () use ($m, $rows) {
        $st = $m->prepare('SELECT name, price FROM items WHERE id = ?');
        for ($i = 0; $i < 20000; $i++) {
            $id = 1 + ($i * 37) % $rows;
            $st->bind_param('i', $id);
            $st->execute();
            $st->get_result()->fetch_all();
        }
    });
    $time('5,000 lookups by index', function () use ($m, $rows) {
        $st = $m->prepare('SELECT id, price FROM items WHERE name = ?');
        for ($i = 0; $i < 5000; $i++) {
            $name = 'item-' . (($i * 101) % $rows);
            $st->bind_param('s', $name);
            $st->execute();
            $st->get_result()->fetch_all();
        }
    });
    $time('count, sum, avg x5', function () use ($m) {
        for ($i = 0; $i < 5; $i++) { $m->query('SELECT count(*), sum(price), avg(price) FROM items')->fetch_all(); }
    });
    $time('GROUP BY x5', function () use ($m) {
        for ($i = 0; $i < 5; $i++) { $m->query('SELECT substr(day, 1, 7), count(*), sum(price) FROM items GROUP BY substr(day, 1, 7)')->fetch_all(); }
    });
    $time('read every row', function () use ($m) {
        $m->query('SELECT * FROM items')->fetch_all();
    });
    $time('UPDATE every row', function () use ($m) {
        $m->query('UPDATE items SET price = price * 1.1');
    });
    $time('DELETE half', function () use ($m) {
        $m->query('DELETE FROM items WHERE id % 2 = 0');
    });
    $m->close();
    foreach ($t as $k => $v) { $best[$k] = isset($best[$k]) ? min($best[$k], $v) : $v; }
}
foreach ($best as $k => $v) { printf("%-28s %8.3f s\n", $k, $v); }

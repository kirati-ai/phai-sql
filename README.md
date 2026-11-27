# phai-database

Phai's own database engine, written in Rust. A `.phdb` file is byte for byte a SQLite 3 file, so
DB Browser for SQLite, Adminer and Python open it too, and SQLite's published file format is the
blueprint.

- The plan, stage by stage, is in [docs/blueprint.md](docs/blueprint.md).
- Where the work stands is in [HANDOFF.md](HANDOFF.md).

## Stage 1: reading (done)

```rust
let db = phai_database::Database::open("shop.phdb")?;
for t in db.tables() {
    println!("{} ({} columns)", t.name, t.columns.len());
}
for row in db.rows("customers")? {
    println!("{:?}", row?.values);
}
```

## Stage 2: SQL that reads (written)

```rust
let db = phai_database::Database::open("shop.phdb")?;
let r = db.query("SELECT city, count(*) FROM customers WHERE age > ? GROUP BY city ORDER BY 2 DESC", &[30.into()])?;
println!("{:?}", r.columns);
for row in r.rows {
    println!("{row:?}");
}
```

SELECT with joins, GROUP BY, DISTINCT, UNION, ORDER BY, LIMIT, subqueries, views and WITH, the
core, aggregate and date functions, and MySQL's backquotes, `LIMIT a, b`, `SHOW TABLES` and
`DESCRIBE`. Tested query for query against real SQLite.

Try it on any SQLite file:

```powershell
cargo run --release --example dump -- D:\path\to\shop.db
```

To check it against real SQLite (it prints no values):

```powershell
cargo run --release --example verify -- D:\path\to\shop.db
```

## Licence

MIT, like Phai's other runtime libraries. See [LICENSE](LICENSE).

//! Writing to tables with partial indexes (WHERE) and indexes on expressions, against SQLite:
//! the same rows, the same errors, and integrity_check (which checks every index's entries
//! against the table) ok on phai-sql's file.

mod common;
use common::Pair;

#[test]
fn partial_indexes() {
    let p = Pair::new("ix-partial");
    p.run("CREATE TABLE po(id INTEGER PRIMARY KEY, customer TEXT, status TEXT, amount REAL)");
    p.run("CREATE INDEX po_open ON po(customer) WHERE status = 'open'");
    p.run("CREATE UNIQUE INDEX po_one_open ON po(customer, status) WHERE status = 'open'");
    p.run("CREATE INDEX po_big ON po(amount DESC) WHERE amount > 100");
    p.run("INSERT INTO po(customer, status, amount) VALUES ('ann', 'open', 50), ('ann', 'done', 500), ('bob', 'open', 150), ('ann', 'done', 7)");
    // Only one open order a customer: the partial UNIQUE index.
    p.run("INSERT INTO po(customer, status, amount) VALUES ('ann', 'open', 1)");
    p.run("INSERT INTO po(customer, status, amount) VALUES ('bob', 'done', 1)");
    p.run("UPDATE po SET status = 'open' WHERE customer = 'ann' AND amount = 7");
    p.run("UPDATE po SET status = 'done' WHERE customer = 'ann' AND status = 'open'");
    p.run("UPDATE po SET status = 'open' WHERE customer = 'ann' AND amount = 7");
    p.run("UPDATE po SET amount = amount * 10");
    p.run("DELETE FROM po WHERE amount > 4000");
    p.run("INSERT OR REPLACE INTO po(customer, status, amount) VALUES ('bob', 'open', 3)");
    // An index made over rows already there.
    p.run("CREATE INDEX po_done ON po(id) WHERE status = 'done'");
    p.run("CREATE UNIQUE INDEX po_bad ON po(customer) WHERE amount > 0");
    p.same("SELECT * FROM po ORDER BY id");
    p.same("SELECT customer FROM po WHERE status = 'open' ORDER BY customer");
    p.finish();
}

#[test]
fn indexes_on_expressions() {
    let p = Pair::new("ix-expr");
    p.run("CREATE TABLE person(id INTEGER PRIMARY KEY, name TEXT, email TEXT, born TEXT)");
    p.run("CREATE UNIQUE INDEX person_email ON person(lower(email))");
    p.run("CREATE INDEX person_year ON person(substr(born, 1, 4), name COLLATE NOCASE)");
    p.run("CREATE INDEX person_len ON person(length(name) * 2 + id) WHERE name IS NOT NULL");
    p.run("INSERT INTO person(name, email, born) VALUES ('Ann', 'Ann@X.com', '1990-01-02'), ('bob', 'bob@x.com', '1985-05-05'), (NULL, 'z@x.com', NULL)");
    p.run("INSERT INTO person(name, email) VALUES ('Ann2', 'ANN@x.COM')");
    p.run("UPDATE person SET email = 'new@x.com' WHERE name = 'bob'");
    p.run("UPDATE person SET email = upper(email)");
    p.run("UPDATE person SET email = 'BOB@X.COM' WHERE id = 1");
    p.run("DELETE FROM person WHERE id = 3");
    p.run("INSERT INTO person(name, email, born) SELECT name || '!', 'c' || id || email, born FROM person");
    p.run("CREATE INDEX person_bad ON person(nosuch(name))");
    p.run("CREATE INDEX person_bad ON person(nocol + 1)");
    p.same("SELECT id, name, email, born FROM person ORDER BY id");
    p.finish();
}

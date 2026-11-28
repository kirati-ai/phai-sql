//! Triggers (sqlite.org/lang_createtrigger.html), against SQLite: each statement run on both
//! files, the results and the files compared.

mod common;
use common::Pair;

fn setup(p: &Pair) {
    p.run("CREATE TABLE item(id INTEGER PRIMARY KEY, name TEXT, qty INT DEFAULT 0, price REAL)");
    p.run("CREATE TABLE log(n INTEGER PRIMARY KEY, what TEXT, a, b, c)");
}

#[test]
fn before_and_after_on_each_change() {
    let p = Pair::new("trg-basic");
    setup(&p);
    p.run("CREATE TRIGGER i_after AFTER INSERT ON item BEGIN INSERT INTO log(what, a, b, c) VALUES ('ins', NEW.id, NEW.name, NEW.qty); END");
    p.run("CREATE TRIGGER i_before BEFORE INSERT ON item BEGIN INSERT INTO log(what, a, b, c) VALUES ('before ins', NEW.id, NEW.rowid, NEW.price); END");
    p.run("CREATE TRIGGER u_after AFTER UPDATE ON item BEGIN INSERT INTO log(what, a, b, c) VALUES ('upd', OLD.qty, NEW.qty, NEW.id); END");
    p.run("CREATE TRIGGER u_before BEFORE UPDATE ON item FOR EACH ROW BEGIN INSERT INTO log(what, a, b) VALUES ('before upd', old.name, new.name); END");
    p.run("CREATE TRIGGER d_after AFTER DELETE ON item BEGIN INSERT INTO log(what, a, b) VALUES ('del', OLD.id, OLD.name); END");
    p.run("CREATE TRIGGER d_before BEFORE DELETE ON item BEGIN INSERT INTO log(what, a) VALUES ('before del', old.rowid); END");
    p.run("INSERT INTO item(name, qty, price) VALUES ('pen', 3, '1.5'), ('ink', 10, 2)");
    p.run("INSERT INTO item VALUES (10, 'cap', '7', 0.25)");
    p.run("UPDATE item SET qty = qty + 1 WHERE qty < 8");
    p.run("UPDATE item SET name = upper(name)");
    p.run("DELETE FROM item WHERE id = 10");
    p.run("DELETE FROM item");
    p.same("SELECT * FROM log ORDER BY n");
    p.same("SELECT type, name, tbl_name, rootpage, sql FROM sqlite_master WHERE type = 'trigger' ORDER BY name");
    p.finish();
}

#[test]
fn update_of_when_and_order() {
    let p = Pair::new("trg-when");
    setup(&p);
    p.run("CREATE TRIGGER only_price AFTER UPDATE OF price ON item BEGIN INSERT INTO log(what, a, b) VALUES ('price', OLD.price, NEW.price); END");
    p.run("CREATE TRIGGER big AFTER INSERT ON item WHEN NEW.qty > 5 BEGIN INSERT INTO log(what, a) VALUES ('big', NEW.name); END");
    p.run("CREATE TRIGGER t1 AFTER INSERT ON item BEGIN INSERT INTO log(what, a) VALUES ('first made', NEW.id); END");
    p.run("CREATE TRIGGER t2 AFTER INSERT ON item BEGIN INSERT INTO log(what, a) VALUES ('second made', NEW.id); END");
    p.run("CREATE TRIGGER many AFTER DELETE ON item BEGIN INSERT INTO log(what, a) VALUES ('one', OLD.id); INSERT INTO log(what, a) VALUES ('two', OLD.id); UPDATE log SET c = 'seen' WHERE a = OLD.id; END");
    p.run("INSERT INTO item(name, qty, price) VALUES ('a', 1, 1.0), ('b', 9, 2.0)");
    p.run("UPDATE item SET qty = 2");
    p.run("UPDATE item SET price = price * 2 WHERE name = 'b'");
    p.run("UPDATE item SET qty = 3, price = 5 WHERE name = 'a'");
    p.run("DELETE FROM item WHERE name = 'a'");
    p.same("SELECT * FROM log ORDER BY n");
    p.finish();
}

#[test]
fn triggers_that_change_their_table_and_others() {
    let p = Pair::new("trg-chain");
    setup(&p);
    p.run("CREATE TABLE total(k INTEGER PRIMARY KEY, n INT)");
    p.run("INSERT INTO total VALUES (1, 0)");
    p.run("CREATE TRIGGER add_n AFTER INSERT ON item BEGIN UPDATE total SET n = n + NEW.qty WHERE k = 1; END");
    p.run("CREATE TRIGGER sub_n AFTER DELETE ON item BEGIN UPDATE total SET n = n - OLD.qty WHERE k = 1; END");
    p.run("CREATE TRIGGER fix_n AFTER UPDATE OF qty ON item BEGIN UPDATE total SET n = n - OLD.qty + NEW.qty WHERE k = 1; END");
    // A trigger on total, fired by item's triggers.
    p.run("CREATE TRIGGER watch AFTER UPDATE ON total BEGIN INSERT INTO log(what, a, b) VALUES ('total', OLD.n, NEW.n); END");
    // Changes its own table: it doesn't fire itself again (recursive_triggers off).
    p.run("CREATE TRIGGER stamp AFTER INSERT ON item BEGIN UPDATE item SET name = name || '!' WHERE id = NEW.id; END");
    p.run("INSERT INTO item(name, qty) VALUES ('x', 4), ('y', 6)");
    p.run("UPDATE item SET qty = qty * 10");
    p.run("DELETE FROM item WHERE qty > 50");
    // BEFORE DELETE that deletes the row itself, and one that deletes the next.
    p.run("CREATE TRIGGER gone BEFORE DELETE ON item BEGIN DELETE FROM item WHERE id = OLD.id + 1; END");
    p.run("INSERT INTO item(name, qty) VALUES ('p', 1), ('q', 2), ('r', 3), ('s', 4)");
    p.run("DELETE FROM item");
    p.same("SELECT * FROM item ORDER BY id");
    p.same("SELECT * FROM total");
    p.same("SELECT * FROM log ORDER BY n");
    p.finish();
}

#[test]
fn raise() {
    let p = Pair::new("trg-raise");
    setup(&p);
    p.run("CREATE TRIGGER no_neg BEFORE INSERT ON item WHEN NEW.qty < 0 BEGIN SELECT RAISE(ABORT, 'qty must not be negative'); END");
    p.run("CREATE TRIGGER skip BEFORE INSERT ON item WHEN NEW.name = 'skip' BEGIN SELECT RAISE(IGNORE); END");
    p.run("CREATE TRIGGER keep BEFORE DELETE ON item WHEN OLD.name = 'keep' BEGIN SELECT RAISE(IGNORE); END");
    p.run("CREATE TRIGGER lock BEFORE UPDATE OF price ON item BEGIN SELECT CASE WHEN NEW.price > 100 THEN RAISE(FAIL, 'too dear') END; END");
    p.run("INSERT INTO item(name, qty) VALUES ('a', 1)");
    p.run("INSERT INTO item(name, qty) VALUES ('b', -1)");
    p.run("INSERT INTO item(name, qty) VALUES ('c', 2), ('d', -5), ('e', 3)");
    p.run("INSERT INTO item(name, qty) VALUES ('skip', 1), ('keep', 2), ('f', 4)");
    p.run("DELETE FROM item WHERE qty > 1");
    p.run("UPDATE item SET price = 50");
    p.run("UPDATE item SET price = id * 60");
    p.run("SELECT RAISE(ABORT, 'outside')");
    p.run("BEGIN");
    p.run("CREATE TRIGGER back BEFORE INSERT ON item WHEN NEW.name = 'undo' BEGIN SELECT RAISE(ROLLBACK, 'all undone'); END");
    p.run("INSERT INTO item(name) VALUES ('kept for now')");
    p.run("INSERT INTO item(name) VALUES ('undo')");
    p.run("COMMIT");
    p.same("SELECT * FROM item ORDER BY id");
    p.same("SELECT name FROM sqlite_master WHERE type = 'trigger' ORDER BY name");
    p.finish();
}

#[test]
fn instead_of_on_views() {
    let p = Pair::new("trg-view");
    setup(&p);
    p.run("CREATE VIEW stock AS SELECT id, name, qty * 2 AS twice FROM item");
    p.run("INSERT INTO stock(name) VALUES ('x')");
    p.run("CREATE TRIGGER stock_ins INSTEAD OF INSERT ON stock BEGIN INSERT INTO item(name, qty) VALUES (NEW.name, NEW.twice / 2); END");
    p.run("CREATE TRIGGER stock_upd INSTEAD OF UPDATE ON stock BEGIN UPDATE item SET name = NEW.name, qty = NEW.twice / 2 WHERE id = OLD.id; END");
    p.run("CREATE TRIGGER stock_del INSTEAD OF DELETE ON stock BEGIN DELETE FROM item WHERE id = OLD.id; INSERT INTO log(what, a) VALUES ('view del', OLD.name); END");
    p.run("INSERT INTO stock(name, twice) VALUES ('a', 4), ('b', 10)");
    p.run("INSERT INTO stock VALUES (NULL, 'c', 6)");
    p.run("UPDATE stock SET twice = twice + 2 WHERE name <> 'b'");
    p.run("UPDATE stock SET name = 'B' WHERE twice = 10");
    p.run("DELETE FROM stock WHERE twice > 7");
    p.same("SELECT * FROM item ORDER BY id");
    p.same("SELECT * FROM log ORDER BY n");
    p.run("DROP VIEW stock");
    p.same("SELECT name FROM sqlite_master WHERE type = 'trigger'");
    p.finish();
}

#[test]
fn create_and_drop_errors() {
    let p = Pair::new("trg-ddl");
    setup(&p);
    p.run("CREATE VIEW v AS SELECT * FROM item");
    for q in [
        "CREATE TRIGGER a AFTER INSERT ON nosuch BEGIN SELECT 1; END",
        "CREATE TRIGGER a INSTEAD OF INSERT ON item BEGIN SELECT 1; END",
        "CREATE TRIGGER a BEFORE INSERT ON v BEGIN SELECT 1; END",
        "CREATE TRIGGER a AFTER DELETE ON v BEGIN SELECT 1; END",
        "CREATE TRIGGER a AFTER INSERT ON sqlite_master BEGIN SELECT 1; END",
        "CREATE TRIGGER a AFTER INSERT ON item BEGIN END",
        "CREATE TRIGGER a AFTER INSERT ON item BEGIN CREATE TABLE z(x); END",
        "CREATE TRIGGER a AFTER INSERT ON item BEGIN SELECT 1; END",
        "CREATE TRIGGER a AFTER INSERT ON item BEGIN SELECT 2; END",
        "CREATE TRIGGER IF NOT EXISTS a AFTER INSERT ON item BEGIN SELECT 2; END",
        "CREATE TRIGGER b AFTER INSERT ON item BEGIN INSERT INTO log(what) VALUES (NEW.nosuch); END",
        "INSERT INTO item(name) VALUES ('x')",
        "DROP TRIGGER b",
        "INSERT INTO item(name) VALUES ('x')",
        "DROP TRIGGER b",
        "DROP TRIGGER IF EXISTS b",
        "CREATE TRIGGER c BEFORE UPDATE ON item BEGIN SELECT 1; END",
        "CREATE TEMP TRIGGER d AFTER INSERT ON item BEGIN INSERT INTO log(what) VALUES ('temp trigger'); END",
        "INSERT INTO item(name) VALUES ('y')",
        "DROP TRIGGER d",
        "INSERT INTO item(name) VALUES ('z')",
        "DROP TABLE item",
    ] {
        p.run(q);
    }
    p.same("SELECT type, name, tbl_name FROM sqlite_master ORDER BY name");
    p.same("SELECT * FROM log ORDER BY n");
    p.finish();
}

#[test]
fn kept_through_vacuum_and_made_again() {
    let p = Pair::new("trg-vacuum");
    setup(&p);
    p.run("CREATE TRIGGER t AFTER INSERT ON item BEGIN INSERT INTO log(what) VALUES ('one'); END");
    p.run("INSERT INTO item(name) VALUES ('a')");
    p.run("DROP TRIGGER t");
    // The same name, another body: the new one runs.
    p.run("CREATE TRIGGER t AFTER INSERT ON item BEGIN INSERT INTO log(what) VALUES ('two'); END");
    p.run("INSERT INTO item(name) VALUES ('b')");
    p.run("VACUUM");
    p.run("INSERT INTO item(name) VALUES ('c')");
    // A TEMP table's trigger, and RETURNING beside a trigger.
    p.run("CREATE TEMP TABLE tt(x)");
    p.run("CREATE TRIGGER tt_ins AFTER INSERT ON tt BEGIN INSERT INTO log(what, a) VALUES ('temp', NEW.x); END");
    p.run("INSERT INTO tt VALUES (5)");
    p.same("SELECT name FROM sqlite_temp_master");
    p.same("UPDATE item SET qty = 7 WHERE name = 'a' RETURNING id, qty");
    p.same("SELECT * FROM log ORDER BY n");
    p.same("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY name");
    p.finish();
}

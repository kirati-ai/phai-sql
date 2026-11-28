//! The JSON functions (sqlite.org/json1.html), against SQLite: each expression must give the
//! same value, or the same error, on both.

mod common;
use common::Pair;

fn each(p: &Pair, exprs: &[&str]) {
    for e in exprs {
        p.same(&format!("SELECT {e}"));
    }
}

#[test]
fn reading_json() {
    let p = Pair::new("json-read");
    each(&p, &[
        "json(' { \"a\" : [1, 2.50, -3e2, true, null, \"x\\u0041\\n\"] } ')",
        "json('[]'), json('{}'), json('\"s\"'), json('12'), json(12), json(1.5), json(NULL)",
        "json_valid('{\"a\":1}'), json_valid('{a:1}'), json_valid('[1,]'), json_valid(NULL), json_valid('12'), json_valid('')",
        "json_type('{\"a\":[1,2.5,\"t\",null,true,{}]}'), json_type('[1]', '$[0]'), json_type('[1.5]', '$[0]'), json_type('{\"a\":\"x\"}', '$.a')",
        "json_type('{\"a\":[1,2]}', '$.a'), json_type('{\"a\":{}}', '$.a'), json_type('[null,true,false]', '$[0]'), json_type('[null,true,false]', '$[2]'), json_type('[1]', '$[5]')",
        "json_extract('{\"a\":2,\"c\":[4,5,{\"f\":7}]}', '$'), json_extract('{\"a\":2,\"c\":[4,5,{\"f\":7}]}', '$.c')",
        "json_extract('{\"a\":2,\"c\":[4,5,{\"f\":7}]}', '$.c[2]'), json_extract('{\"a\":2,\"c\":[4,5,{\"f\":7}]}', '$.c[2].f'), json_extract('{\"a\":2,\"c\":[4,5]}', '$.x')",
        "json_extract('{\"a\":2,\"c\":[4,5,{\"f\":7}]}', '$.c', '$.a'), json_extract('{\"a\":\"xyz\"}', '$.a'), json_extract('{\"a\":null}', '$.a'), json_extract('[1,2,3]', '$[#-1]'), json_extract('[1,2,3]', '$[#-3]')",
        "json_extract('{\"a b\":1,\"c.d\":2}', '$.\"a b\"'), json_extract('{\"a b\":1,\"c.d\":2}', '$.\"c.d\"'), json_extract('[true,false]', '$[0]'), json_extract('[1e3]', '$[0]'), json_extract('[\"\\u00e9\\t\"]', '$[0]')",
        "'{\"a\":2,\"c\":[4,5,{\"f\":7}]}' -> '$', '{\"a\":2,\"c\":[4,5,{\"f\":7}]}' -> '$.c', '{\"a\":2,\"c\":[4,5,{\"f\":7}]}' -> 'c', '{\"a\":2,\"c\":[4,5,{\"f\":7}]}' -> '$.c[2].f'",
        "'{\"a\":\"xyz\"}' -> '$.a', '{\"a\":\"xyz\"}' ->> '$.a', '{\"a\":\"xyz\"}' ->> 'a', '[11,22,33]' -> 1, '[11,22,33]' ->> 2, '{\"a\":null}' -> 'a', '{\"a\":null}' ->> 'a', '{\"x\":1}' -> 'y'",
        "json_array_length('[1,2,3,4]'), json_array_length('[]'), json_array_length('{\"one\":[1,2,3]}', '$.one'), json_array_length('{\"one\":[1,2,3]}'), json_array_length('{\"one\":[1,2,3]}', '$.two')",
    ]);
    // Errors.
    p.run("SELECT json('{\"a\":')");
    p.run("SELECT json_extract('[1]', 'x')");
    p.run("SELECT json_extract('[1]', '$[')");
    p.run("SELECT '[11,22,33]' -> -1");
    p.finish();
}

#[test]
fn making_json() {
    let p = Pair::new("json-make");
    each(&p, &[
        "json_array(1, 2.5, 'three', NULL, json('[4]'), '[5]', json_array(6, json_object('seven', 7)))",
        "json_array(), json_object(), json_array(1.0, 0.1, 1e20, -0.5, 100000000000000000000.0)",
        "json_object('a', 2, 'c', json('{\"e\":5}'), 'd', '{\"e\":5}', 'q\"', 'line\nbreak', 'tab', char(9))",
        "json_quote(3.14159), json_quote('verdant'), json_quote('[1]'), json_quote(json('[1]')), json_quote(NULL), json_quote('a\"b\\\\c')",
        "json_object('ข้าว', 'ไทย', 'emoji', '😀')",
        "json(json_object('x', json_array(1, 2), 'y', json_object()))",
    ]);
    p.run("SELECT json_object('a')");
    p.run("SELECT json_object(1, 2)");
    p.finish();
}

#[test]
fn changing_json() {
    let p = Pair::new("json-edit");
    each(&p, &[
        "json_insert('[1,2,3,4]', '$[#]', 99), json_insert('[1,[2,3],4]', '$[1][#]', 99), json_insert('{\"a\":2,\"c\":4}', '$.a', 99), json_insert('{\"a\":2,\"c\":4}', '$.e', 99)",
        "json_replace('{\"a\":2,\"c\":4}', '$.a', 99), json_replace('{\"a\":2,\"c\":4}', '$.e', 99), json_set('{\"a\":2,\"c\":4}', '$.a', 99), json_set('{\"a\":2,\"c\":4}', '$.e', 99)",
        "json_set('{\"a\":2,\"c\":4}', '$.c', '[97,96]'), json_set('{\"a\":2,\"c\":4}', '$.c', json('[97,96]')), json_set('{\"a\":2,\"c\":4}', '$.c', json_array(97, 96))",
        "json_set('{}', '$.a.b', 1), json_set('{}', '$.a[0]', 1), json_set('[1]', '$[5]', 2), json_set('{\"a\":1}', '$', 9), json_set('[1,2]', '$[#-1]', 9)",
        "json_remove('[0,1,2,3,4]', '$[2]'), json_remove('[0,1,2,3,4]', '$[2]', '$[0]'), json_remove('[0,1,2,3,4]', '$[0]', '$[2]'), json_remove('[0,1,2,3,4]', '$[#-1]', '$[0]')",
        "json_remove('{\"x\":25,\"y\":42}'), json_remove('{\"x\":25,\"y\":42}', '$.z'), json_remove('{\"x\":25,\"y\":42}', '$.y'), json_remove('{\"x\":25,\"y\":42}', '$')",
        "json_patch('{\"a\":1,\"b\":2}', '{\"c\":3,\"d\":4}'), json_patch('{\"a\":[1,2],\"b\":2}', '{\"a\":9}'), json_patch('{\"a\":[1,2],\"b\":2}', '{\"a\":null}')",
        "json_patch('{\"a\":1,\"b\":2}', '{\"a\":9,\"b\":null,\"c\":8}'), json_patch('{\"a\":{\"x\":1,\"y\":2},\"b\":3}', '{\"a\":{\"y\":9},\"c\":8}'), json_patch('[1]', '{\"a\":1}'), json_patch('{\"a\":1}', '[2]')",
    ]);
    p.finish();
}

#[test]
fn json_in_tables() {
    let p = Pair::new("json-table");
    p.run("CREATE TABLE doc(id INTEGER PRIMARY KEY, body TEXT)");
    p.run("INSERT INTO doc(body) VALUES ('{\"name\":\"ann\",\"tags\":[\"a\",\"b\"],\"age\":30}'), ('{\"name\":\"bob\",\"tags\":[],\"age\":25}'), ('{\"name\":\"cy\"}')");
    p.same("SELECT id, body ->> 'name', json_array_length(body, '$.tags'), body -> '$.tags[0]' FROM doc ORDER BY id");
    p.same("SELECT body ->> '$.name' FROM doc WHERE body ->> '$.age' > 26");
    p.same("SELECT json_group_array(body ->> 'name') FROM doc");
    p.same("SELECT json_group_object(body ->> 'name', body ->> 'age') FROM doc");
    p.same("SELECT json_group_array(json_object('id', id, 'n', body ->> 'name')) FROM doc");
    p.run("UPDATE doc SET body = json_set(body, '$.age', coalesce(body ->> 'age', 0) + 1, '$.seen', json('true'))");
    p.same("SELECT body FROM doc ORDER BY id");
    p.finish();
}

/// json_each and json_tree in FROM, against SQLite (all columns but id and parent: SQLite's ids
/// are offsets into its binary JSON, phai-sql's count the rows).
#[test]
fn json_each_and_json_tree() {
    let p = Pair::new("json-each");
    let cols = "key, value, type, atom, fullkey, path";
    let docs = ["'[1, 2.5, \"three\", null, true, [4, 5], {\"six\": 6}]'", "'{\"a\": 1, \"b c\": [2, 3], \"d\": {\"e\": \"x\"}}'", "'5'", "'\"text\"'", "'[]'"];
    for d in docs {
        p.same(&format!("SELECT {cols} FROM json_each({d})"));
        p.same(&format!("SELECT {cols} FROM json_tree({d})"));
    }
    p.same(&format!("SELECT {cols} FROM json_each('{{\"a\": [1, {{\"b\": 2}}]}}', '$.a')"));
    p.same(&format!("SELECT {cols} FROM json_tree('{{\"a\": [1, {{\"b\": 2}}]}}', '$.a')"));
    p.same(&format!("SELECT {cols} FROM json_each('{{\"a\": 1}}', '$.zz')"));
    // SELECT * gives the eight columns, json and root hidden (id left out of the comparison).
    p.same("SELECT key, value, type, atom, parent, fullkey, path FROM (SELECT * FROM json_each('[10, 20]'))");
    // Reading the table before it, row by row.
    p.run("CREATE TABLE doc(id INTEGER PRIMARY KEY, body TEXT)");
    p.run("INSERT INTO doc(body) VALUES ('{\"tags\":[\"red\",\"blue\"]}'), ('{\"tags\":[\"green\"]}'), ('{\"tags\":[]}'), (NULL)");
    p.same("SELECT doc.id, j.value FROM doc, json_each(doc.body, '$.tags') AS j ORDER BY doc.id, j.key");
    p.same("SELECT id FROM doc WHERE EXISTS (SELECT 1 FROM json_each(doc.body, '$.tags') WHERE value = 'blue')");
    p.same("SELECT j.value, count(*) FROM doc JOIN json_each(doc.body, '$.tags') AS j GROUP BY j.value ORDER BY 1");
    p.same("SELECT d.id, j.fullkey FROM doc AS d LEFT JOIN json_tree(d.body) AS j ON j.type = 'text' ORDER BY 1, 2");
    p.run("SELECT * FROM json_each()");
    p.finish();
}

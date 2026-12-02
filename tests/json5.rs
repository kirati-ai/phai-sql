//! JSON5 read by every JSON function as SQLite 3.54.1 reads it (json.c's
//! jsonTranslateTextToBlob), and written back as canonical JSON as it writes it
//! (jsonTranslateBlobToText); json_valid()'s FLAGS (1: JSON, 2: JSON5).

mod common;
use common::Pair;

#[test]
fn json5_in_and_canonical_out() {
    let p = Pair::new("json5");
    p.run("CREATE TABLE z(a)");
    for j in [
        "{a:1}",
        "{''a'':''b''}",
        "[1,2,]",
        "{\"a\":1,}",
        "/* c */ [1]",
        "[1] // x",
        "[1] /* end */",
        "0x1F",
        "[+5, .5, 5., -.5, +.5, 5.e3, -0x1A, 0XfF]",
        "[Infinity, -Infinity, NaN, +inf, -infinity, QNaN, snan]",
        "''it\\''s''",
        "\"\\x41\\v\\0\"",
        "{$k_1: 2, _x: 3}",
        "[0X10, -0x10]",
        "{a:{b:[1,{c:2,},],},}",
        "[''say \"hi\"'']",
        "[\"a\\\nb\"]",
        "[1 ,2]",
        "{\"a\" : 1}",
        "[1.]",
        "[''\\x4a\\x4B'']",
        "[0x1234567890ABCDEF0]",
        "\"tab\tx\"",
        "[\u{a0}1,\u{3000}2\u{feff}]",
        "[\"\u{1}\"]",
        // Malformed either way.
        "[01]",
        "[.e1]",
        "[0x]",
        "{1:2}",
        "[,1]",
        "[1,,2]",
        "{a:1,,}",
        "[true1]",
        "[1e]",
        "[\"\\q\"]",
        "/* open [1]",
    ] {
        p.run(&format!("SELECT json('{j}'), json_valid('{j}'), json_valid('{j}', 2), json_valid('{j}', 3), json_type('{j}')"));
        p.same(&format!("SELECT json_valid('{j}'), json_valid('{j}', 2), json_valid('{j}', 1)"));
    }
    for q in [
        "SELECT json_extract('{a:0x10, b:.5, c:Infinity, d:''x\\''y''}', '$.a', '$.b', '$.c', '$.d')",
        "SELECT typeof(json_extract('{c:Infinity}', '$.c')), json_extract('{c:-Infinity}', '$.c') < 0, json_extract('{a:0x10}', '$.a') + 1",
        "SELECT key, value, type FROM json_each('{a:1, b:''x'', c:[1,2,], d:NaN}')",
        "SELECT json_valid('[1]', 4), json_valid('{a:1}', 1), json_valid('{a:1}', 2), json_valid(5, 1), json_valid(NULL, 2)",
        "SELECT '{a:[1,2,3]}' -> '$.a', '{a:[1,2,3]}' ->> '$.a[1]'",
        "SELECT json_set('{a:1}', '$.b', 2), json_array_length('[1,2,]'), json_type('{a:.5}', '$.a')",
        "SELECT json('{ใช่:''ภาษาไทย''}')",
    ] {
        p.same(q);
    }
    p.run("SELECT json_valid('[1]', 0)");
    p.run("SELECT json_valid('[1]', 16)");
    p.finish();
}

//! One query asked of the bundled SQLite and of phai-sql, both answers printed:
//! cargo run --release --example ask -- "<setup sql>" "<query>"
use rusqlite::types::ValueRef;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let c = rusqlite::Connection::open_in_memory().unwrap();
    let db = phai_sql::Database::in_memory().unwrap();
    // A setup that fails is shown, not a panic: an error is often what is being compared.
    let sa = c.execute_batch(&a[0]).map_err(|e| e.to_string());
    let sb = db.execute(&a[0], &[]).map(|_| ()).map_err(|e| e.to_string());
    if sa.is_err() || sb.is_err() {
        println!("setup:  sqlite {sa:?}
        ours   {sb:?}");
    }
    println!("SQLite {}", rusqlite::version());
    match c.prepare(&a[1]) {
        Ok(mut st) => {
            let n = st.column_count();
            let rows: Result<Vec<String>, _> = st.query_map([], |r| Ok((0..n).map(|i| match r.get_ref(i).unwrap() {
                ValueRef::Null => "NULL".to_string(),
                ValueRef::Integer(x) => x.to_string(),
                ValueRef::Real(x) => format!("{x:?}"),
                ValueRef::Text(t) => format!("'{}'", String::from_utf8_lossy(t)),
                ValueRef::Blob(b) => format!("x'{}'", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
            }).collect::<Vec<_>>().join(" | "))).unwrap().collect();
            println!("  sqlite: {rows:?}");
        }
        Err(e) => println!("  sqlite error: {e}"),
    }
    match db.query(&a[1], &[]) {
        Ok(r) => println!("  ours:   {:?}", r.rows),
        Err(e) => println!("  ours error: {e}"),
    }
}

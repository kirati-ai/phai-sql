//! Review step 4a (Fable 5.2, 2026-11-30), the date and time functions: each difference it
//! confirmed against SQLite 3.54.1, and a sweep of time strings and modifiers asked of both.
//! (The local time zone is the computer's; nothing here depends on daylight saving.)

mod common;
use common::{key, ours_key, Pair};

/// A query's rows, or its error, from each side.
fn answer(p: &Pair, sql: &str) -> (String, String) {
    let theirs = (|| -> rusqlite::Result<String> {
        let mut st = p.c.prepare(sql)?;
        let n = st.column_count();
        let rows: Vec<String> = st
            .query_map([], |r| Ok((0..n).map(|i| key(r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|")))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows.join("\n"))
    })()
    .unwrap_or_else(|e| format!("error: {e}"));
    let ours = match p.db.query(sql, &[]) {
        Ok(r) => r.rows.iter().map(|r| r.iter().map(ours_key).collect::<Vec<_>>().join("|")).collect::<Vec<_>>().join("\n"),
        Err(e) => format!("error: {e}"),
    };
    (theirs, ours)
}

/// Every query must give the same rows on both; all the differences are listed.
fn sweep(name: &str, queries: &[String]) {
    let p = Pair::new(name);
    let mut bad = Vec::new();
    for q in queries {
        let (a, b) = answer(&p, q);
        if a != b {
            bad.push(format!("{q}\n    SQLite:   {a}\n    phai-sql: {b}"));
        }
    }
    let n = bad.len();
    bad.truncate(40);
    assert!(n == 0, "{name}: {n} of {} queries differ:\n{}", queries.len(), bad.join("\n"));
    p.finish();
}

fn q(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn confirmed_differences() {
    sweep("r4a-dt-confirmed", &q(&[
        "SELECT datetime(1700000000,'auto')",
        "SELECT datetime(2460000.5,'auto'), datetime(-1,'auto'), datetime(1e12,'auto'), datetime(1700000000,'+1 day','auto')",
        "SELECT date('2024-01-31','+1 month','floor'), date('2024-01-31','+1 month','ceiling')",
        "SELECT date('2024-03-31','-1 month','floor'), date('2024-02-29','+1 year','floor'), date('2024-02-29','+1 year')",
        "SELECT datetime('2024-01-01','+01:00'), datetime('2024-01-01','-01:30:15.5'), datetime('2024-01-01','+24:00')",
        "SELECT date('2024-01-01','+0001-00-00'), date('2024-01-31','+0000-01-00'), date('2024-01-31','-0000-01-00'), datetime('2024-01-31','+0001-01-01 10:30')",
        "SELECT date('2024-01-01','+00001-00-00'), date('2024-01-01','0001-00-00'), date('2024-01-01','+0001-12-00'), date('2024-01-01','+0001-00-31')",
        "SELECT date('2024-01-01','+1e1 day'), date('2024-01-01','+1.5e1 days'), date('2024-01-01','1e1 day')",
        "SELECT date('2024-01-15','weekday 1.0'), date('2024-01-15','weekday 1.5'), date('2024-01-15','weekday 7')",
        "SELECT date('subsec') IS NOT NULL, date('subsecond') IS NOT NULL, length(datetime('subsec'))",
        "SELECT date('2024-01-15','weekday -0'), date('2024-01-15','weekday -1'), date('2024-01-15','weekday -3'), date('2024-01-15','weekday 3')",
        // NULL in SQLite: no spaces around, no 'julianday'/'unixepoch' past the first modifier.
        "SELECT date(' 2024-01-01'), date('now '), date('2024-01-01','+1 day ')",
        "SELECT datetime(1700000000,' unixepoch'), datetime('2024-01-01Z'), datetime('2024-01-01+01:00')",
        "SELECT datetime('2024-01-01 10:00+15:00'), datetime('2024-01-01','julianday'), datetime(10,'+1 day','julianday'), datetime(10,'subsec','unixepoch')",
        // Fractional seconds are cut off, not rounded.
        "SELECT time('23:59:59.9999'), datetime('2024-12-31 23:59:59.9996'), unixepoch('1970-01-01 00:00:00.9999')",
        "SELECT datetime('9999-12-31 23:59:59.9999'), time('10:00:00.9995','subsec'), julianday('2024-01-01 00:00:00.0004')",
        "SELECT time('24:00'), date('2024-01-01 24:00'), datetime('2024-12-31 24:00'), datetime('2024-02-28 24:00:00'), time('24:00:01'), time('24:01')",
        "SELECT datetime('2024-01-01  10:00'), datetime('2024-01-01T 10:00'), date('2024-01-01T'), datetime('2024-01-01TT10:00'), date('2024-01-01 ')",
        "SELECT datetime('2024-06-01 12:00Z','utc'), datetime('2024-06-01 12:00+02:00','utc'), datetime('2024-06-01 12:00+00:00','utc')",
        "SELECT strftime('%y','2024-01-01'), strftime('a%','2024-01-01'), strftime('%','2024-01-01'), strftime('%Q','2024-01-01')",
        "SELECT strftime('%V','2021-01-03'), strftime('%G %g %V','2021-01-03'), strftime('%G %g %V','2024-12-30'), strftime('%G %V','2020-12-31')",
        "SELECT strftime('%J','2024-03-10 14:07:09.123'), strftime('%J','2000-01-01'), strftime('%J', 2460375.088300035)",
        "SELECT strftime('%F','-0001-06-01'), strftime('%Y','-0001-06-01'), date('-0001-06-01'), strftime('%g','-0001-06-01')",
        "SELECT strftime('%Y'), strftime(NULL), strftime('%Y', NULL), strftime('x', '2024-01-01', NULL)",
        "SELECT strftime(), typeof(strftime())",
    ]));
}

/// Time strings as SQLite reads them, each with a set of modifiers, through every function.
#[test]
fn sweep_values_and_modifiers() {
    let values = [
        "'2024-01-15'", "'2024-01-15 10:20'", "'2024-01-15 10:20:30'", "'2024-01-15 10:20:30.123'",
        "'2024-01-15T10:20:30.5678'", "'2024-01-15 10:20:30.999999'", "'2024-02-29 23:59:59'", "'2023-02-29'",
        "'2023-02-31 12:00'", "'2024-04-31'", "'2024-12-31 23:59:59.999'", "'0000-01-01'", "'-4713-11-24 12:00'",
        "'-4713-11-24 11:59'", "'-0001-03-01'", "'9999-12-31'", "'9999-12-31 23:59:59'", "'1970-01-01'", "'1969-12-31 23:59:59'",
        "'10:20'", "'10:20:30.25'", "'24:00'", "'24:00:00.0'", "'00:00'", "'2024-01-15 10:20+05:30'", "'2024-01-15 10:20 -03:00'",
        "'2024-01-15 10:20z'", "'2024-01-15 10:20 Z '", "'2024-01-15 10:20+14:59'", "'2024-01-15 10:20+5:30'", "'2024-01-15 10:20:30 '",
        "'2024-1-15'", "'24-01-15'", "'2024/01/15'", "'2024-13-01'", "'2024-00-10'", "'2024-01-00'", "'2024-01-32'",
        "'10:60'", "'25:00'", "'10:20:60'", "'10:20:30.'", "'10:20:30.x'", "'2460000.5'", "' 2460000.5 '", "'2460000.5x'",
        "'1e6'", "'.5'", "'+1'", "'-1'", "'now'", "'NOW'", "''", "'x'", "'2024-01-15 10'", "'2024-01-15 10:2'",
        "2460000", "2460000.25", "0", "-0.5", "5373484.4999", "5373484.5", "1700000000", "1700000000.5", "-1700000000",
        "253402300799", "253402300800", "-210866760000", "-210866760001", "1e300", "x'323032342d30312d3135'", "NULL",
    ];
    let mods = [
        None, Some("'+1 day'"), Some("'-1 days'"), Some("'+1.5 days'"), Some("'+36 hours'"), Some("'-90 minutes'"),
        Some("'+30.5 seconds'"), Some("'+1 month'"), Some("'-1 month'"), Some("'+13 months'"), Some("'-25 months'"),
        Some("'+1.5 months'"), Some("'+1 year'"), Some("'-1 year'"), Some("'+0.5 years'"), Some("'+1 MONTHS'"), Some("'+1 dayss'"),
        Some("'+1  day'"), Some("' +1 day'"), Some("'1 day'"), Some("'+1day'"), Some("'+1 fortnight'"), Some("'+5373485 days'"),
        Some("'+5373484 days'"), Some("'+14713 years'"), Some("'-14712 years'"), Some("'+176546 months'"),
        Some("'start of day'"), Some("'start of month'"), Some("'start of year'"), Some("'start of week'"), Some("'START OF DAY'"),
        Some("'end of day'"), Some("'end of month'"), Some("'end of year'"), Some("'end of week'"),
        Some("'weekday 0'"), Some("'weekday 3'"), Some("'weekday 6'"), Some("'weekday -2'"), Some("'weekday 7'"), Some("'weekday -7'"),
        Some("'weekday  2'"), Some("'weekday 2 '"), Some("'weekday 2e0'"), Some("'weekday'"),
        Some("'unixepoch'"), Some("'julianday'"), Some("'auto'"), Some("'subsec'"), Some("'subsecond'"), Some("'SUBSEC'"),
        Some("'floor'"), Some("'ceiling'"), Some("'utc'"), Some("'localtime'"),
        Some("'+01:30'"), Some("'-01:30'"), Some("'+1:30'"), Some("'+01:30:15.25'"), Some("'+23:59:59.999'"), Some("'+24:00'"),
        Some("'+0001-02-03'"), Some("'-0001-02-03'"), Some("'+0000-11-30'"), Some("'+0000-12-00'"), Some("'+0001-02-03 04:05'"),
        Some("'+0001-02-03 04:05:06.7'"), Some("'+0001-02-03T04:05'"), Some("'+0001-02-03 4:05'"), Some("'+00010-02-03'"),
        Some("'+1.0e0 hour'"), Some("'+1e'"), Some("'+.5 day'"), Some("'+5. days'"), Some("'-.5 day'"), Some("'+ 1 day'"),
        Some("'nonsense'"), Some("''"), Some("NULL"), Some("1"), Some("'+1 day'||char(0)||'x'"),
    ];
    let mut queries = Vec::new();
    for v in values {
        for m in mods {
            let a = match m {
                None => v.to_string(),
                Some(m) => format!("{v}, {m}"),
            };
            if v.to_ascii_lowercase().contains("now") && !matches!(m, Some(x) if x.contains("NULL")) {
                queries.push(format!("SELECT date({a}) IS NULL, typeof(julianday({a}))"));
                continue;
            }
            queries.push(format!(
                "SELECT date({a}), time({a}), datetime({a}), julianday({a}), unixepoch({a}), strftime('%Y-%m-%d %H:%M:%f %j %w %u %W %U %V %G %g %s %J %e %k %l %I %p %P %R %T %F %S %M %%', {a})"
            ));
        }
    }
    sweep("r4a-dt-sweep", &queries);
}

/// Two modifiers in a row: state carried from one to the next (raw numbers, floor, subsec, UTC).
#[test]
fn sweep_modifier_pairs() {
    let values = ["'2024-01-31 10:20:30.456'", "'2023-12-31'", "1700000000", "2460000.5", "'12:00'", "'2024-03-31 10:00+02:00'"];
    let mods = [
        "'+1 month'", "'-1 month'", "'+1 year'", "'floor'", "'ceiling'", "'subsec'", "'unixepoch'", "'auto'", "'julianday'",
        "'utc'", "'localtime'", "'start of month'", "'end of month'", "'weekday 1'", "'+12:00'", "'+0000-01-00'", "'+1 day'",
    ];
    let mut queries = Vec::new();
    for v in values {
        for a in mods {
            for b in mods {
                let args = format!("{v}, {a}, {b}");
                queries.push(format!("SELECT datetime({args}), time({args}), julianday({args}), unixepoch({args}), strftime('%s %f %j', {args})"));
            }
        }
    }
    sweep("r4a-dt-pairs", &queries);
}

/// strftime's format text: every letter after %, and text around them.
#[test]
fn strftime_specifiers() {
    let mut queries = Vec::new();
    for c in (b'!'..=b'~').map(char::from) {
        let f = if c == '\'' { "''".to_string() } else { c.to_string() };
        queries.push(format!("SELECT strftime('<%{f}>', '2024-03-10 14:07:09.123'), strftime('%{f}', '0005-01-01 00:00:00', 'subsec')"));
    }
    for d in ["'2021-01-01'", "'2021-01-04'", "'2020-12-28'", "'2026-12-31'", "'2027-01-01'", "'2004-01-01'", "'2010-01-03'", "'0000-01-01'", "'-0100-12-31'", "'9999-12-31 23:59:59.999'"] {
        queries.push(format!("SELECT strftime('%G-%g-%V-%W-%U-%j-%u-%w', {d}), strftime('%s %f %J', {d}, 'subsec'), strftime('%I %l %p %P', {d}, '+12 hours')"));
    }
    queries.push("SELECT strftime('héllo %Y ไทย', '2024-01-01'), strftime('', '2024-01-01'), strftime(5, '2024-01-01'), strftime(1.5, '2024-01-01')".into());
    sweep("r4a-dt-strftime", &queries);
}

/// What date.c carries from one step to the next, which a simpler model gets wrong.
#[test]
fn carried_state() {
    sweep("r4a-dt-state", &q(&[
        "SELECT date('2023-02-31'), date('2023-02-31','subsec'), datetime('2023-02-31 10:00','subsec'), date('2023-02-31','+0 days')",
        "SELECT datetime('2024-01-01 10:00:00.123','subsec','utc'), datetime('2024-01-01 10:00:00.123','utc','subsec')",
        "SELECT date('2024-01-15','weekday 1e-0'), date('2024-01-16','weekday 1e-0'), date('2024-01-15','weekday -6.0')",
        "SELECT datetime(1e10,'start of day'), datetime(1e10,'localtime'), datetime(1e10,'localtime','utc'), datetime(-1,'end of day')",
        "SELECT datetime('2024-01-01','end of month','subsec'), datetime('2024-12-15','end of year','subsec'), datetime('2024-02-10','end of month')",
        "SELECT datetime('2024-01-01','+464269060799 seconds'), datetime('2024-01-01','+4.6427e14 seconds'), datetime('2024-01-01','-4.6426e14 seconds','+4.6426e14 seconds')",
        "SELECT datetime('2024-01-01','+176545 months'), datetime('0001-01-01','+14712 years'), datetime('2024-01-01','-14713 years')",
        "SELECT julianday('2024-01-01','+01:00+02:00'), datetime('2024-01-01','+01:00Z'), datetime('2024-01-01','+01:00 '), datetime('2024-01-01','+0001-00-00 01:00Z')",
        "SELECT datetime('1900-06-01 12:00','localtime'), datetime('2100-06-01 12:00','localtime','utc'), datetime('-1000-06-01','localtime')",
        "SELECT unixepoch('2024-01-01','subsec'), unixepoch('1969-12-31 23:59:59.5'), unixepoch('1969-12-31 23:59:59.5','subsec'), strftime('%s','1969-12-31 23:59:59.5','subsec')",
    ]));
}

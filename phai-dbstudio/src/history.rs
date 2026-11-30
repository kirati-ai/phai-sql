//! The queries run, remembered (as SSMS keeps recent queries): when, where, how long, what came
//! of it, the SQL - `history.txt` beside the connections (saved.rs), the latest last, at most
//! [`KEEP`]. A line each, its fields between tabs; a tab, a line end or a backslash in a field is
//! written `\t`, `\n`, `\\`.

use std::path::PathBuf;

/// How many queries are remembered; older ones go.
pub const KEEP: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// `2026-11-30 07:15:02`, this computer's time.
    pub when: String,
    /// The connection and database: `shop.phdb`, `root@db1:3306 (MySQL) · sales`.
    pub place: String,
    pub seconds: f64,
    /// What came of it: `3 row(s) · 0.02 s`, `Error: ...`.
    pub result: String,
    pub sql: String,
}

fn file() -> PathBuf {
    crate::saved::folder().join("history.txt")
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace("\r\n", "\n").replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn line(e: &Entry) -> String {
    [escape(&e.when), escape(&e.place), format!("{:.3}", e.seconds), escape(&e.result), escape(&e.sql)].join("\t")
}

fn parse(l: &str) -> Option<Entry> {
    let f: Vec<&str> = l.split('\t').collect();
    if f.len() != 5 {
        return None;
    }
    Some(Entry { when: unescape(f[0]), place: unescape(f[1]), seconds: f[2].parse().unwrap_or(0.0), result: unescape(f[3]), sql: unescape(f[4]) })
}

/// Every query remembered, the oldest first.
pub fn load() -> Vec<Entry> {
    std::fs::read_to_string(file()).map(|t| t.lines().filter_map(parse).collect()).unwrap_or_default()
}

/// `list` remembered in place of what was (the latest [`KEEP`]).
pub fn save(list: &[Entry]) {
    let from = list.len().saturating_sub(KEEP);
    let text: String = list[from..].iter().map(|e| line(e) + "\n").collect();
    let _ = std::fs::create_dir_all(crate::saved::folder());
    let _ = std::fs::write(file(), text);
}

/// A query run, remembered.
pub fn add(e: Entry) {
    if e.sql.trim().is_empty() {
        return;
    }
    let mut list = load();
    list.push(e);
    save(&list);
}

/// This computer's time now, `2026-11-30 07:15:02`.
pub fn now() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// The entries whose SQL, place or result has every word of `find` (any case), the latest first.
pub fn find(list: &[Entry], find: &str) -> Vec<usize> {
    let words: Vec<String> = find.split_whitespace().map(|w| w.to_lowercase()).collect();
    (0..list.len())
        .rev()
        .filter(|&i| {
            let e = &list[i];
            let hay = format!("{}\n{}\n{}", e.sql, e.place, e.result).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect()
}

/// The SQL's first line, for a row of the list.
pub fn first_line(sql: &str) -> String {
    let l = sql.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    if sql.trim().lines().count() > 1 {
        format!("{l} \u{2026}")
    } else {
        l.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_written_and_read_back() {
        let e = Entry { when: "2026-11-30 07:15:02".into(), place: "shop.phdb".into(), seconds: 0.25, result: "Error: no\tsuch".into(), sql: "SELECT 'a\\b'\r\nFROM t;\n-- done".into() };
        let back = parse(&line(&e)).unwrap();
        assert_eq!(back.sql, "SELECT 'a\\b'\nFROM t;\n-- done", "line ends as LF");
        assert_eq!(back.result, e.result);
        assert!(!line(&e).contains('\n'), "one line");
        assert_eq!((back.when, back.place, back.seconds), (e.when, e.place, 0.25));
        assert!(parse("too\tfew").is_none());
    }

    #[test]
    fn found_by_words_the_latest_first() {
        let list: Vec<Entry> = ["SELECT * FROM orders", "UPDATE customer SET x = 1", "SELECT name FROM customer"].iter().map(|s| Entry { sql: s.to_string(), place: "shop".into(), ..Default::default() }).collect();
        assert_eq!(find(&list, "customer"), vec![2, 1]);
        assert_eq!(find(&list, "select CUSTOMER"), vec![2]);
        assert_eq!(find(&list, ""), vec![2, 1, 0]);
        assert_eq!(first_line("\n  SELECT 1\nFROM t"), "SELECT 1 \u{2026}");
        assert_eq!(first_line("SELECT 1"), "SELECT 1");
    }
}

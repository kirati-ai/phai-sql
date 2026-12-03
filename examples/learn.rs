//! Learn SQL with Phai: builds the guide in docs/learn (Thai and English HTML) from the chapters in
//! docs/learn/src. Every SQL example is run as the page is made, on phai-sql and on SQLite (the
//! referee) each from a fresh copy of the practice shop: the result shown is phai-sql's, and the
//! build fails when the two engines disagree, so no page shows a result that isn't true.
//!
//!   cargo run --release --example learn               (every chapter)
//!   cargo run --release --example learn -- 05-like    (chapters whose name starts so; only checks)
//!
//! A chapter is `NN-name.th.md` and `NN-name.en.md`, listed in `toc.txt`. Its Markdown:
//! `#`/`##`/`###` headings, paragraphs, `- ` and `1. ` lists, `| a | b |` tables, `> ` notes
//! (`> [!TIP]`, `> [!WARN]`, `> [!NOTE]` first), inline `code`, **bold**, *italic*, [link](url),
//! and fenced blocks. A ```` ```sql ```` block runs and shows its result; after `sql` may come:
//! `norun` (shown, not run), `hide` (run, not shown), `error` (must fail on both: the message is
//! shown), `answer` (an exercise's answer: folded away, run on a copy so it changes nothing),
//! `phai` (run on phai-sql only, for what SQLite doesn't have), `all` (every row shown, not 20).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use phai_sql::{Database, Value};
use rusqlite::types::ValueRef;

const SHOWN_ROWS: usize = 20;

fn main() {
    let only: Option<String> = std::env::args().nth(1);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs").join("learn");
    let src = root.join("src");
    let toc = read_toc(&src.join("toc.txt"));
    let practice = std::fs::read_to_string(src.join("practice.sql")).expect("practice.sql");
    let work = std::env::temp_dir().join(format!("phai-learn-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();

    let mut problems = Vec::new();
    let mut pages: HashMap<(String, Lang), String> = HashMap::new();
    let mut titles: HashMap<(String, Lang), String> = HashMap::new();
    for ch in toc.iter().filter_map(|e| if let Entry::Chapter(c) = e { Some(c) } else { None }) {
        for lang in [Lang::Th, Lang::En] {
            if only.as_ref().is_some_and(|o| !ch.starts_with(o.as_str())) {
                titles.insert((ch.clone(), lang), ch.clone());
                continue;
            }
            let path = src.join(format!("{ch}.{}.md", lang.code()));
            let md = match std::fs::read_to_string(&path) {
                Ok(md) => md,
                // PHAI_LEARN_DRAFT=1: a chapter not written yet gets a page that says so.
                Err(_) if std::env::var_os("PHAI_LEARN_DRAFT").is_some() => format!("# {ch}

{}
", lang.t("(กำลังเขียน)", "(being written)")),
                Err(_) => {
                    problems.push(format!("{}: missing", path.display()));
                    continue;
                }
            };
            let md = md.replace("\r\n", "\n");
            let title = md.lines().find_map(|l| l.strip_prefix("# ")).unwrap_or(ch).trim().to_string();
            titles.insert((ch.clone(), lang), title);
            let dir = work.join(format!("{ch}-{}", lang.code()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut run = Runner::new(&dir, &practice, lang);
            let body = render(&md, &mut run);
            for p in run.problems {
                problems.push(format!("{ch}.{}.md: {p}", lang.code()));
            }
            pages.insert((ch.clone(), lang), body);
        }
    }
    if only.is_none() {
        for lang in [Lang::Th, Lang::En] {
            let path = src.join(format!("index.{}.md", lang.code()));
            let md = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
            let title = md.lines().find_map(|l| l.strip_prefix("# ")).unwrap_or("").trim().to_string();
            titles.insert(("index".into(), lang), title);
            let dir = work.join(format!("index-{}", lang.code()));
            std::fs::create_dir_all(&dir).unwrap();
            let mut run = Runner::new(&dir, &practice, lang);
            let body = render(&md, &mut run);
            problems.extend(run.problems.into_iter().map(|p| format!("index.{}.md: {p}", lang.code())));
            pages.insert(("index".into(), lang), body);
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    if !problems.is_empty() {
        for p in &problems {
            eprintln!("{p}");
        }
        eprintln!("{} problem(s); nothing written", problems.len());
        std::process::exit(1);
    }
    if only.is_some() {
        println!("checked {} page(s): every example agrees with SQLite", pages.len());
        return;
    }
    write_site(&root, &toc, &pages, &titles);
    println!("wrote {} pages into {}", pages.len() + 1, root.display());
}

// ---------------------------------------------------------------- the table of contents

enum Entry {
    /// A part's title: Thai, English.
    Part(String, String),
    Chapter(String),
}

fn read_toc(path: &Path) -> Vec<Entry> {
    let text = std::fs::read_to_string(path).expect("toc.txt");
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")) {
        if let Some(p) = line.strip_prefix("== ") {
            let (th, en) = p.split_once('|').expect("== Thai | English");
            out.push(Entry::Part(th.trim().into(), en.trim().into()));
        } else {
            out.push(Entry::Chapter(line.into()));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Lang {
    Th,
    En,
}

impl Lang {
    fn code(self) -> &'static str {
        match self {
            Lang::Th => "th",
            Lang::En => "en",
        }
    }
    fn t(self, th: &'static str, en: &'static str) -> &'static str {
        match self {
            Lang::Th => th,
            Lang::En => en,
        }
    }
}

// ---------------------------------------------------------------- running the examples

struct Runner {
    dir: PathBuf,
    ours: Database,
    theirs: rusqlite::Connection,
    lang: Lang,
    copies: usize,
    problems: Vec<String>,
}

/// What one statement gave.
enum Outcome {
    Rows { columns: Vec<String>, rows: Vec<Vec<Value>> },
    Changed(usize),
    Done,
    Failed(String),
}

impl Runner {
    fn new(dir: &Path, practice: &str, lang: Lang) -> Runner {
        let (o, t) = (dir.join("ours.phdb"), dir.join("theirs.db"));
        let theirs = rusqlite::Connection::open(&t).unwrap();
        theirs.execute_batch(practice).unwrap();
        theirs.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        let ours = Database::create(&o).unwrap();
        ours.execute(practice, &[]).unwrap();
        ours.execute("PRAGMA foreign_keys = ON", &[]).unwrap();
        Runner { dir: dir.to_path_buf(), ours, theirs, lang, copies: 0, problems: Vec::new() }
    }

    /// An exercise's answer runs on copies of both files, so it changes nothing that follows.
    fn on_copy<T>(&mut self, f: impl FnOnce(&mut Runner) -> T) -> T {
        self.copies += 1;
        let (o, t) = (self.dir.join(format!("ours-{}.phdb", self.copies)), self.dir.join(format!("theirs-{}.db", self.copies)));
        std::fs::copy(self.dir.join("ours.phdb"), &o).unwrap();
        std::fs::copy(self.dir.join("theirs.db"), &t).unwrap();
        let ours = std::mem::replace(&mut self.ours, Database::open_writable(&o).unwrap());
        let theirs = std::mem::replace(&mut self.theirs, rusqlite::Connection::open(&t).unwrap());
        self.ours.execute("PRAGMA foreign_keys = ON", &[]).unwrap();
        self.theirs.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        let r = f(self);
        self.ours = ours;
        self.theirs = theirs;
        r
    }

    /// Runs one statement on both engines (or on phai-sql alone) and checks they agree.
    fn run(&mut self, sql: &str, phai_only: bool, expect_error: bool) -> Outcome {
        let ours = self.run_ours(sql);
        if phai_only {
            if expect_error != matches!(ours, Outcome::Failed(_)) {
                self.problems.push(format!("phai-sql {}: {sql}", if expect_error { "did not fail" } else { "failed" }));
                if let Outcome::Failed(m) = &ours {
                    self.problems.push(format!("  {m}"));
                }
            }
            return ours;
        }
        let theirs = self.run_theirs(sql);
        let agree = match (&ours, &theirs) {
            (Outcome::Rows { columns: c1, rows: r1 }, Outcome::Rows { columns: c2, rows: r2 }) => {
                if c1 != c2 {
                    self.problems.push(format!("column names differ: {c1:?} / SQLite {c2:?}: {sql}"));
                }
                r1.len() == r2.len() && r1.iter().zip(r2).all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y)))
            }
            (Outcome::Changed(a), Outcome::Changed(b)) => a == b,
            (Outcome::Done | Outcome::Changed(_), Outcome::Done | Outcome::Changed(_)) => true,
            (Outcome::Failed(a), Outcome::Failed(b)) => {
                if !a.contains(b.as_str()) {
                    self.problems.push(format!("error messages differ: phai-sql {a:?} / SQLite {b:?}: {sql}"));
                }
                true
            }
            _ => false,
        };
        if !agree {
            self.problems.push(format!("phai-sql and SQLite disagree: {sql}\n    phai-sql: {}\n    SQLite:   {}", brief(&ours), brief(&theirs)));
        }
        if expect_error != matches!(theirs, Outcome::Failed(_)) {
            self.problems.push(format!("{}: {sql}{}", if expect_error { "expected an error" } else { "unexpected error" }, if let Outcome::Failed(m) = &theirs { format!("\n    {m}") } else { String::new() }));
        }
        ours
    }

    fn run_ours(&self, sql: &str) -> Outcome {
        let returns_rows = returns_rows(sql);
        if returns_rows {
            match self.ours.query(sql, &[]) {
                Ok(r) => Outcome::Rows { columns: r.columns, rows: r.rows },
                Err(e) => Outcome::Failed(clean(&e.to_string())),
            }
        } else {
            match self.ours.execute(sql, &[]) {
                Ok(n) if is_change(sql) => Outcome::Changed(n),
                Ok(_) => Outcome::Done,
                Err(e) => Outcome::Failed(clean(&e.to_string())),
            }
        }
    }

    fn run_theirs(&self, sql: &str) -> Outcome {
        let mut st = match self.theirs.prepare(sql) {
            Ok(s) => s,
            Err(e) => return Outcome::Failed(sqlite_msg(e, sql)),
        };
        let n = st.column_count();
        if n == 0 || !returns_rows(sql) {
            return match st.raw_execute() {
                Ok(_) if is_change(sql) => Outcome::Changed(self.theirs.changes() as usize),
                Ok(_) => Outcome::Done,
                Err(e) => Outcome::Failed(sqlite_msg(e, sql)),
            };
        }
        let columns: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let mut rows = Vec::new();
        let mut q = st.raw_query();
        loop {
            match q.next() {
                Ok(Some(r)) => rows.push(
                    (0..n)
                        .map(|i| match r.get_ref(i).unwrap() {
                            ValueRef::Null => Value::Null,
                            ValueRef::Integer(x) => Value::Integer(x),
                            ValueRef::Real(x) => Value::Real(x),
                            ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
                            ValueRef::Blob(b) => Value::Blob(b.to_vec()),
                        })
                        .collect(),
                ),
                Ok(None) => break,
                Err(e) => return Outcome::Failed(sqlite_msg(e, sql)),
            }
        }
        Outcome::Rows { columns, rows }
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Real(x), Value::Real(y)) => x.to_bits() == y.to_bits() || x == y,
        _ => a == b,
    }
}

fn brief(o: &Outcome) -> String {
    match o {
        Outcome::Rows { rows, .. } => format!("{} row(s) {:?}", rows.len(), rows.iter().take(5).collect::<Vec<_>>()),
        Outcome::Changed(n) => format!("{n} row(s) changed"),
        Outcome::Done => "done".into(),
        Outcome::Failed(m) => format!("error: {m}"),
    }
}

fn clean(m: &str) -> String {
    m.trim_start_matches("SQL error: ").to_string()
}

fn sqlite_msg(e: rusqlite::Error, sql: &str) -> String {
    let m = match e {
        rusqlite::Error::SqliteFailure(_, Some(m)) => m,
        e => e.to_string(),
    };
    // rusqlite adds where in the statement SQLite stopped: " in <sql> at offset N".
    match m.find(&format!(" in {sql}")) {
        Some(i) => m[..i].to_string(),
        None => m,
    }
}

fn first_word(sql: &str) -> String {
    let s = strip_comments(sql);
    s.split(|c: char| !c.is_ascii_alphabetic()).find(|w| !w.is_empty()).unwrap_or("").to_ascii_uppercase()
}

fn strip_comments(sql: &str) -> String {
    sql.lines().map(|l| if l.trim_start().starts_with("--") { "" } else { l }).collect::<Vec<_>>().join("\n")
}

fn has_word(sql: &str, w: &str) -> bool {
    strip_comments(sql).split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|x| x.eq_ignore_ascii_case(w))
}

fn returns_rows(sql: &str) -> bool {
    match first_word(sql).as_str() {
        "SELECT" | "VALUES" => true,
        "WITH" => !(has_word(sql, "INSERT") || has_word(sql, "UPDATE") || has_word(sql, "DELETE") || has_word(sql, "REPLACE")) || has_word(sql, "RETURNING"),
        "INSERT" | "UPDATE" | "DELETE" | "REPLACE" => has_word(sql, "RETURNING"),
        "PRAGMA" => !sql.contains('='),
        _ => false,
    }
}

fn is_change(sql: &str) -> bool {
    matches!(first_word(sql).as_str(), "INSERT" | "UPDATE" | "DELETE" | "REPLACE" | "WITH")
}

/// A block's statements: split at `;` outside quotes and comments, a CREATE TRIGGER kept whole
/// up to its END.
fn split_statements(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = sql.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        cur.push(c);
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '\'' | '"' | '`' => quote = Some(c),
                '[' => quote = Some(']'),
                '-' if chars.peek() == Some(&'-') => {
                    for c in chars.by_ref() {
                        cur.push(c);
                        if c == '\n' {
                            break;
                        }
                    }
                }
                ';' => {
                    let trigger = first_word(&cur) == "CREATE" && has_word(&cur, "TRIGGER");
                    let ended = {
                        let t = cur.trim_end_matches(';').trim_end();
                        t.len() >= 3 && t.get(t.len() - 3..).is_some_and(|e| e.eq_ignore_ascii_case("END"))
                    };
                    if !trigger || ended {
                        let s = cur.trim().to_string();
                        if !strip_comments(&s).trim().trim_matches(';').is_empty() {
                            out.push(s);
                        }
                        cur.clear();
                    }
                }
                _ => {}
            },
        }
    }
    if !strip_comments(&cur).trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

// ---------------------------------------------------------------- Markdown to HTML

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Inline Markdown: `code`, **bold**, *italic*, [text](url).
fn inline(s: &str) -> String {
    let mut out = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut String| {
        out.push_str(&esc(text));
        text.clear();
    };
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('`') {
            if let Some(end) = rest[1..].find('`') {
                flush(&mut text, &mut out);
                let code = &rest[1..1 + end];
                if looks_like_sql(code) {
                    let _ = write!(out, "<code class=\"sql\">{}</code>", highlight(code));
                } else {
                    let _ = write!(out, "<code>{}</code>", esc(code));
                }
                i += end + 2;
                continue;
            }
        }
        if let Some(k) = rest.strip_prefix("<kbd>") {
            if let Some(end) = k.find("</kbd>") {
                flush(&mut text, &mut out);
                let _ = write!(out, "<kbd>{}</kbd>", esc(&k[..end]));
                i += 5 + end + 6;
                continue;
            }
        }
        if rest.starts_with("**") {
            if let Some(end) = rest[2..].find("**") {
                flush(&mut text, &mut out);
                let _ = write!(out, "<strong>{}</strong>", inline(&rest[2..2 + end]));
                i += end + 4;
                continue;
            }
        }
        if rest.starts_with('*') && rest.len() > 1 && !rest[1..].starts_with(' ') {
            if let Some(end) = rest[1..].find('*') {
                flush(&mut text, &mut out);
                let _ = write!(out, "<em>{}</em>", inline(&rest[1..1 + end]));
                i += end + 2;
                continue;
            }
        }
        if rest.starts_with('[') {
            if let Some(close) = rest.find("](") {
                if let Some(end) = rest[close..].find(')') {
                    flush(&mut text, &mut out);
                    let label = &rest[1..close];
                    let url = &rest[close + 2..close + end];
                    let ext = url.starts_with("http");
                    let _ = write!(out, "<a href=\"{}\"{}>{}</a>", esc(url), if ext { " rel=\"noopener\"" } else { "" }, inline(label));
                    i += close + end + 1;
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        text.push(ch);
        i += ch.len_utf8();
        let _ = b;
    }
    flush(&mut text, &mut out);
    out
}

fn looks_like_sql(code: &str) -> bool {
    let w = first_word(code);
    code.contains(' ') && matches!(w.as_str(), "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "CREATE" | "WITH" | "DROP" | "ALTER" | "BEGIN" | "PRAGMA" | "REPLACE")
}

const KEYWORDS: &[&str] = &[
    "ABORT", "ACTION", "ADD", "AFTER", "ALL", "ALTER", "ALWAYS", "AND", "AS", "ASC", "AUTOINCREMENT", "BEFORE", "BEGIN", "BETWEEN", "BY", "CASCADE", "CASE", "CAST", "CHECK", "COLLATE", "COLUMN", "COMMIT", "CONFLICT", "CONSTRAINT", "CREATE", "CROSS", "CURRENT", "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "DEFAULT", "DEFERRED", "DELETE", "DESC", "DISTINCT", "DO", "DROP", "EACH", "ELSE", "END", "ESCAPE", "EXCEPT", "EXCLUDE", "EXISTS", "FILTER", "FIRST", "FOLLOWING", "FOR", "FOREIGN", "FROM", "FULL", "GENERATED", "GLOB", "GROUP", "GROUPS", "HAVING", "IF", "IGNORE", "IMMEDIATE", "IN", "INDEX", "INNER", "INSERT", "INSTEAD", "INTERSECT", "INTO", "IS", "JOIN", "KEY", "LAST", "LEFT", "LIKE", "LIMIT", "MATERIALIZED", "NATURAL", "NO", "NOT", "NOTHING", "NULL", "NULLS", "OF", "OFFSET", "ON", "OR", "ORDER", "OTHERS", "OUTER", "OVER", "PARTITION", "PRAGMA", "PRECEDING", "PRIMARY", "RANGE", "RECURSIVE", "REFERENCES", "RELEASE", "RENAME", "REPLACE", "RESTRICT", "RETURNING", "RIGHT", "ROLLBACK", "ROW", "ROWS", "SAVEPOINT", "SELECT", "SET", "STORED", "STRICT", "TABLE", "TEMP", "THEN", "TIES", "TO", "TRANSACTION", "TRIGGER", "UNBOUNDED", "UNION", "UNIQUE", "UPDATE", "USING", "VALUES", "VIEW", "VIRTUAL", "WHEN", "WHERE", "WINDOW", "WITH", "WITHOUT",
];
const TYPES: &[&str] = &["INTEGER", "INT", "TEXT", "REAL", "BLOB", "NUMERIC", "VARCHAR", "BOOLEAN", "ANY"];

/// SQL coloured: keywords, types, functions, strings, numbers, comments.
fn highlight(sql: &str) -> String {
    let mut out = String::new();
    let cs: Vec<char> = sql.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '-' && cs.get(i + 1) == Some(&'-') {
            let s = i;
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
            let _ = write!(out, "<span class=\"c\">{}</span>", esc(&cs[s..i].iter().collect::<String>()));
        } else if c == '\'' {
            let s = i;
            i += 1;
            while i < cs.len() {
                if cs[i] == '\'' {
                    if cs.get(i + 1) == Some(&'\'') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            let _ = write!(out, "<span class=\"s\">{}</span>", esc(&cs[s..i].iter().collect::<String>()));
        } else if c.is_ascii_digit() && (i == 0 || !(cs[i - 1].is_alphanumeric() || cs[i - 1] == '_')) {
            let s = i;
            while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '.') {
                i += 1;
            }
            let _ = write!(out, "<span class=\"n\">{}</span>", esc(&cs[s..i].iter().collect::<String>()));
        } else if c.is_alphabetic() || c == '_' {
            let s = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            let w: String = cs[s..i].iter().collect();
            let up = w.to_ascii_uppercase();
            let mut j = i;
            while j < cs.len() && cs[j] == ' ' {
                j += 1;
            }
            if KEYWORDS.contains(&up.as_str()) {
                let _ = write!(out, "<span class=\"k\">{}</span>", esc(&w));
            } else if TYPES.contains(&up.as_str()) {
                let _ = write!(out, "<span class=\"t\">{}</span>", esc(&w));
            } else if cs.get(j) == Some(&'(') {
                let _ = write!(out, "<span class=\"f\">{}</span>", esc(&w));
            } else {
                out.push_str(&esc(&w));
            }
        } else {
            out.push_str(&esc(&c.to_string()));
            i += 1;
        }
    }
    out
}

/// A value as SQLite's shell writes it (a real by %!.15g).
fn show(v: &Value) -> (String, &'static str) {
    match v {
        Value::Null => ("NULL".into(), "null"),
        Value::Integer(i) => (i.to_string(), "num"),
        Value::Real(r) => (real(*r), "num"),
        Value::Text(t) => (t.clone(), ""),
        Value::Blob(b) => (format!("x'{}'", b.iter().map(|x| format!("{x:02X}")).collect::<String>()), "blob"),
    }
}

fn real(r: f64) -> String {
    if r.is_nan() {
        return "NULL".into();
    }
    if r.is_infinite() {
        return if r > 0.0 { "Inf".into() } else { "-Inf".into() };
    }
    let e = format!("{r:.14e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if !(-5..15).contains(&exp) {
        let m = mant.trim_end_matches('0').trim_end_matches('.');
        let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") };
        return format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    let digits = (14 - exp).max(0) as usize;
    let s = format!("{r:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s.contains('.') { s } else { format!("{s}.0") }
}

fn result_html(o: &Outcome, lang: Lang, all: bool) -> String {
    match o {
        Outcome::Rows { columns, rows } => {
            let mut h = String::from("<div class=\"result\"><div class=\"scroll\"><table><thead><tr>");
            for c in columns {
                let _ = write!(h, "<th>{}</th>", esc(c));
            }
            h.push_str("</tr></thead><tbody>");
            let shown = if all { rows.len() } else { rows.len().min(SHOWN_ROWS) };
            for r in &rows[..shown] {
                h.push_str("<tr>");
                for v in r {
                    let (t, class) = show(v);
                    if class.is_empty() {
                        let _ = write!(h, "<td>{}</td>", esc(&t));
                    } else {
                        let _ = write!(h, "<td class=\"{class}\">{}</td>", esc(&t));
                    }
                }
                h.push_str("</tr>");
            }
            h.push_str("</tbody></table></div>");
            let n = rows.len();
            let note = match lang {
                Lang::Th if n > shown => format!("{n} แถว (แสดง {shown} แถวแรก)"),
                Lang::Th if n == 0 => "ไม่มีแถว".to_string(),
                Lang::Th => format!("{n} แถว"),
                Lang::En if n > shown => format!("{n} rows (the first {shown} shown)"),
                Lang::En if n == 0 => "no rows".to_string(),
                Lang::En if n == 1 => "1 row".to_string(),
                Lang::En => format!("{n} rows"),
            };
            let _ = write!(h, "<div class=\"count\">{note}</div></div>");
            h
        }
        Outcome::Changed(n) => {
            let t = match lang {
                Lang::Th => format!("เปลี่ยน {n} แถว"),
                Lang::En if *n == 1 => "1 row changed".to_string(),
                Lang::En => format!("{n} rows changed"),
            };
            format!("<div class=\"result ok\">✓ {t}</div>")
        }
        Outcome::Done => format!("<div class=\"result ok\">✓ {}</div>", lang.t("เรียบร้อย", "Done")),
        Outcome::Failed(m) => format!("<div class=\"result err\"><b>{}</b> {}</div>", lang.t("ข้อผิดพลาด:", "Error:"), esc(m)),
    }
}

fn text_result(o: &Outcome) -> String {
    match o {
        Outcome::Rows { columns, rows } => {
            let mut t = format!("    {}
", columns.join(" | "));
            for r in rows {
                t.push_str(&format!("    {}
", r.iter().map(|v| show(v).0).collect::<Vec<_>>().join(" | ")));
            }
            t.push_str(&format!("    ({} rows)", rows.len()));
            t
        }
        o => format!("    {}", brief(o)),
    }
}

fn code_block(sql: &str, badge: Option<&str>) -> String {
    let mut h = String::from("<div class=\"code\">");
    if let Some(b) = badge {
        let _ = write!(h, "<span class=\"badge\">{b}</span>");
    }
    let _ = write!(h, "<button class=\"copy\" type=\"button\" aria-label=\"copy\"><svg viewBox=\"0 0 24 24\" aria-hidden=\"true\"><rect x=\"9\" y=\"9\" width=\"11\" height=\"11\" rx=\"2\"/><path d=\"M5 15V6a2 2 0 0 1 2-2h9\"/></svg></button><pre><code class=\"sql\">{}</code></pre></div>", highlight(sql.trim_end()));
    h
}

fn sql_block(info: &str, sql: &str, run: &mut Runner) -> String {
    let flags: Vec<&str> = info.split_whitespace().skip(1).collect();
    let has = |f: &str| flags.contains(&f);
    let lang = run.lang;
    let phai = has("phai");
    let badge = phai.then_some("Phai SQL");
    if has("norun") {
        return code_block(sql, badge);
    }
    let error = has("error");
    let all = has("all");
    let mut outcomes = Vec::new();
    let mut go = |run: &mut Runner| {
        // In an `error` block, the last statement must fail; those before it set it up.
        let sts = split_statements(sql);
        for (k, st) in sts.iter().enumerate() {
            outcomes.push(run.run(st, phai, error && k + 1 == sts.len()));
        }
    };
    if has("answer") {
        run.on_copy(&mut go);
    } else {
        go(run);
    }
    // PHAI_LEARN_SHOW=1: each statement and what phai-sql gave, as text (for whoever writes a
    // chapter: the words around an example must say what it really gives).
    if std::env::var_os("PHAI_LEARN_SHOW").is_some() && lang == Lang::En {
        println!("--- {}{}", if has("answer") { "[answer] " } else { "" }, sql.trim());
        for o in &outcomes {
            println!("{}", text_result(o));
        }
    }
    if has("hide") {
        return String::new();
    }
    // What a block shows: each result with rows, else the last statement's outcome.
    let mut res = String::new();
    let with_rows: Vec<&Outcome> = outcomes.iter().filter(|o| matches!(o, Outcome::Rows { .. })).collect();
    if !with_rows.is_empty() && !error {
        for o in with_rows {
            res.push_str(&result_html(o, lang, all));
        }
    } else if let Some(o) = outcomes.last() {
        res.push_str(&result_html(o, lang, all));
    }
    let block = format!("{}{res}", code_block(sql, badge));
    if has("answer") {
        format!("<details class=\"answer\"><summary>{}</summary>{block}</details>", lang.t("ดูเฉลย", "Show the answer"))
    } else {
        format!("<div class=\"example\">{block}</div>")
    }
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// A chapter's Markdown as HTML (its `# ` title left to the page).
fn render(md: &str, run: &mut Runner) -> String {
    let lines: Vec<&str> = md.lines().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut para: Vec<&str> = Vec::new();
    let end_para = |para: &mut Vec<&str>, out: &mut String| {
        if !para.is_empty() {
            let _ = write!(out, "<p>{}</p>\n", inline(&para.join(" ")));
            para.clear();
        }
    };
    while i < lines.len() {
        let l = lines[i];
        let t = l.trim_end();
        if let Some(info) = t.strip_prefix("```") {
            end_para(&mut para, &mut out);
            let info = info.trim().to_string();
            let mut body = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_end().starts_with("```") {
                body.push(lines[i]);
                i += 1;
            }
            i += 1;
            let body = body.join("\n");
            if info.split_whitespace().next() == Some("sql") {
                out.push_str(&sql_block(&info, &body, run));
            } else {
                let _ = write!(out, "<pre class=\"plain\">{}</pre>", esc(&body));
            }
            out.push('\n');
            continue;
        }
        if t.is_empty() {
            end_para(&mut para, &mut out);
            i += 1;
            continue;
        }
        if t.starts_with("# ") {
            end_para(&mut para, &mut out);
            i += 1;
            continue;
        }
        for (p, tag) in [("### ", "h3"), ("## ", "h2")] {
            if let Some(h) = t.strip_prefix(p) {
                end_para(&mut para, &mut out);
                let _ = write!(out, "<{tag} id=\"{}\">{}</{tag}>\n", slug(h), inline(h));
                i += 1;
            }
        }
        if i >= lines.len() || lines[i].trim_end() != t {
            continue;
        }
        if t.starts_with("> ") || t == ">" {
            end_para(&mut para, &mut out);
            let mut body = Vec::new();
            while i < lines.len() && (lines[i].starts_with("> ") || lines[i].trim_end() == ">") {
                body.push(lines[i].trim_end().trim_start_matches('>').trim_start());
                i += 1;
            }
            // Phai Studio's help boxes: .note, .warn, .try ("ลองทำ").
            let (kind, body) = match body.first().copied() {
                Some("[!TIP]" | "[!NOTE]") => ("note", &body[1..]),
                Some("[!WARN]") => ("warn", &body[1..]),
                Some("[!TRY]") => ("try", &body[1..]),
                _ => ("note", &body[..]),
            };
            // A box holds paragraphs and lists: its own Markdown, rendered the same way.
            let inner = render(&body.join("
"), run);
            let _ = write!(out, "<div class=\"{kind}\">{inner}</div>\n");
            continue;
        }
        if let Some(lead) = t.strip_prefix(":: ") {
            end_para(&mut para, &mut out);
            let _ = write!(out, "<p class=\"lead\">{}</p>\n", inline(lead));
            i += 1;
            continue;
        }
        if t.starts_with("[[") {
            // Cards, as on Phai Studio's help home: [[page.html|Title|What it is]]
            end_para(&mut para, &mut out);
            out.push_str("<div class=\"cards\">\n");
            while i < lines.len() && lines[i].trim_start().starts_with("[[") {
                let x = lines[i].trim().trim_start_matches("[[").trim_end_matches("]]");
                let mut f = x.splitn(3, '|');
                let (href, title, what) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
                let _ = write!(out, "  <a class=\"card\" href=\"{}\"><b>{}</b><span>{}</span></a>\n", esc(href), inline(title), inline(what));
                i += 1;
            }
            out.push_str("</div>\n");
            continue;
        }
        if t.starts_with("| ") {
            end_para(&mut para, &mut out);
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                rows.push(lines[i].trim());
                i += 1;
            }
            let cells = |r: &str| r.trim_matches('|').split('|').map(|c| c.trim().to_string()).collect::<Vec<_>>();
            out.push_str("<div class=\"scroll\"><table class=\"doc\"><thead><tr>");
            for c in cells(rows[0]) {
                let _ = write!(out, "<th>{}</th>", inline(&c));
            }
            out.push_str("</tr></thead><tbody>");
            for r in rows.iter().skip(2) {
                out.push_str("<tr>");
                for c in cells(r) {
                    let _ = write!(out, "<td>{}</td>", inline(&c));
                }
                out.push_str("</tr>");
            }
            out.push_str("</tbody></table></div>\n");
            continue;
        }
        let bullet = t.starts_with("- ");
        let numbered = t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        if bullet || numbered {
            end_para(&mut para, &mut out);
            let tag = if bullet { "ul" } else { "ol" };
            let _ = write!(out, "<{tag}>");
            while i < lines.len() {
                let x = lines[i].trim_end();
                let item = if bullet { x.strip_prefix("- ") } else { x.split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map(|(_, r)| r) };
                let Some(mut text) = item.map(str::to_string) else {
                    // A continuation line, indented.
                    if x.starts_with("  ") && !x.trim().is_empty() {
                        if out.ends_with("</li>") {
                            out.truncate(out.len() - 5);
                            let _ = write!(out, " {}</li>", inline(x.trim()));
                        }
                        i += 1;
                        continue;
                    }
                    break;
                };
                i += 1;
                while i < lines.len() && lines[i].starts_with("  ") && !lines[i].trim().is_empty() && !lines[i].trim_start().starts_with("- ") {
                    text.push(' ');
                    text.push_str(lines[i].trim());
                    i += 1;
                }
                let _ = write!(out, "<li>{}</li>", inline(&text));
            }
            let _ = write!(out, "</{tag}>\n");
            continue;
        }
        para.push(t);
        i += 1;
    }
    end_para(&mut para, &mut out);
    out
}

// ---------------------------------------------------------------- the pages
//
// The same look as Phai Studio's help (phai-studio/docs/help): its sidebar of folding groups
// with a search box, put away with « and back with ☰; .lead, .note, .warn, .try, .cards, .pager.

const ICON_HOME: &str = r#"<svg class="ni" viewBox="0 0 24 24" aria-hidden="true"><path d="M3 11.5 12 4l9 7.5"/><path d="M5.5 9.5V20h13V9.5"/><path d="M10 20v-5h4v5"/></svg>"#;
const ICON_FOLD: &str = r#"<svg class="ni" viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6"/></svg>"#;
const ICON_CLOSE: &str = r#"<svg class="ni" viewBox="0 0 24 24" aria-hidden="true"><path d="M15 6l-6 6 6 6"/><path d="M20 6l-6 6 6 6"/></svg>"#;
const ICON_OPEN: &str = r#"<svg class="ni" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 6h16M4 12h16M4 18h16"/></svg>"#;
const ICON_LANG: &str = r#"<svg class="ni" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3c2.5 2.7 3.8 5.7 3.8 9s-1.3 6.3-3.8 9c-2.5-2.7-3.8-5.7-3.8-9S9.5 5.7 12 3z"/></svg>"#;

fn chapters(toc: &[Entry]) -> Vec<&String> {
    toc.iter().filter_map(|e| if let Entry::Chapter(c) = e { Some(c) } else { None }).collect()
}

fn write_site(root: &Path, toc: &[Entry], pages: &HashMap<(String, Lang), String>, titles: &HashMap<(String, Lang), String>) {
    let chs = chapters(toc);
    for lang in [Lang::Th, Lang::En] {
        let dir = root.join(lang.code());
        std::fs::create_dir_all(&dir).unwrap();
        let numbered = |c: &String| format!("{}. {}", chs.iter().position(|x| *x == c).unwrap() + 1, titles[&(c.clone(), lang)]);
        for (k, ch) in chs.iter().enumerate() {
            let mut main = format!("<h1>{}</h1>\n", inline(&numbered(ch)));
            main.push_str(&pages[&((*ch).clone(), lang)]);
            main.push_str("<div class=\"pager\">");
            match k.checked_sub(1).map(|j| chs[j]) {
                Some(p) => {
                    let _ = write!(main, "<a href=\"{p}.html\">← {}</a>", inline(&numbered(p)));
                }
                None => {
                    let _ = write!(main, "<a href=\"index.html\">← {}</a>", lang.t("หน้าแรก", "Home"));
                }
            }
            if let Some(n) = chs.get(k + 1) {
                let _ = write!(main, "<a href=\"{n}.html\">{} →</a>", inline(&numbered(n)));
            }
            main.push_str("</div>");
            let html = page(lang, &numbered(ch), &main, &sidebar(toc, titles, lang, ch));
            std::fs::write(dir.join(format!("{ch}.html")), html).unwrap();
        }
        let title = titles[&("index".to_string(), lang)].clone();
        let main = format!("<h1>{}</h1>\n{}", inline(&title), pages[&("index".to_string(), lang)]);
        std::fs::write(dir.join("index.html"), page(lang, &title, &main, &sidebar(toc, titles, lang, "index"))).unwrap();
    }
    std::fs::write(
        root.join("index.html"),
        "<!doctype html>\n<html lang=\"th\">\n<head>\n<meta charset=\"utf-8\">\n<title>เรียน SQL กับ Phai</title>\n<meta http-equiv=\"refresh\" content=\"0; url=th/index.html\">\n</head>\n<body>\n<p><a href=\"th/index.html\">ภาษาไทย</a> · <a href=\"en/index.html\">English</a></p>\n</body>\n</html>\n",
    )
    .unwrap();
    std::fs::write(root.join("learn.css"), STYLE).unwrap();
    std::fs::write(root.join("learn.js"), SCRIPT).unwrap();
    std::fs::copy(root.join("..").join("brand").join("phai-sql-mark.svg"), root.join("mark.svg")).unwrap();
}

fn sidebar(toc: &[Entry], titles: &HashMap<(String, Lang), String>, lang: Lang, current: &str) -> String {
    let other = if lang == Lang::Th { Lang::En } else { Lang::Th };
    let file = format!("{current}.html");
    let mut s = String::from("<nav id=\"nav\">\n");
    let _ = write!(
        s,
        "<div class=\"nav-head\"><a class=\"brand\" href=\"index.html\"><img src=\"../mark.svg\" alt=\"\" width=\"26\" height=\"26\">{}</a><button class=\"nav-close\" type=\"button\" title=\"{close}\" aria-label=\"{close}\">{ICON_CLOSE}</button><input class=\"nav-search\" type=\"search\" placeholder=\"{find}\" aria-label=\"{find}\"></div>\n",
        lang.t("เรียน SQL กับ Phai", "Learn SQL with Phai"),
        close = lang.t("ปิดเมนู", "Close the menu"),
        find = lang.t("ค้นหาในเมนู…", "Search the menu…"),
    );
    s.push_str("<div class=\"nav-body\">\n");
    let here = |c: &str| if c == current { " class=\"here\" aria-current=\"page\"" } else { "" };
    let _ = write!(s, "<a href=\"index.html\"{}>{ICON_HOME}<span>{}</span></a>\n", here("index"), lang.t("หน้าแรก", "Home"));
    // The same page in the other language, as a link of the menu.
    let _ = write!(s, "<a class=\"nav-lang\" href=\"../{oc}/{file}\" hreflang=\"{oc}\" lang=\"{oc}\">{ICON_LANG}<span>{}</span></a>\n", lang.t("English", "ภาษาไทย"), oc = other.code());
    let mut open = false;
    let mut n = 0;
    for e in toc {
        match e {
            Entry::Part(th, en) => {
                if open {
                    s.push_str("</div></details>\n");
                }
                let name = if lang == Lang::Th { th } else { en };
                let _ = write!(s, "<details class=\"grp\" data-key=\"{}\" open><summary>{ICON_FOLD}<span>{}</span></summary><div class=\"grp-body\">\n", esc(en), esc(name));
                open = true;
            }
            Entry::Chapter(c) => {
                n += 1;
                let _ = write!(s, "<a href=\"{c}.html\"{}><span class=\"num\">{n}</span><span>{}</span></a>\n", here(c), inline(&titles[&(c.clone(), lang)]));
            }
        }
    }
    if open {
        s.push_str("</div></details>\n");
    }
    let _ = write!(s, "<p class=\"nav-none\" hidden>{}</p></div>\n</nav>\n<div class=\"nav-shade\"></div>\n", lang.t("ไม่พบหน้าที่ตรงกัน", "No page matches"));
    s
}

fn page(lang: Lang, title: &str, main: &str, sidebar: &str) -> String {
    let site = lang.t("เรียน SQL กับ Phai", "Learn SQL with Phai");
    let full = if title == site { site.to_string() } else { format!("{} - {site}", strip_tags(title)) };
    let head = "<script>try{if(JSON.parse(localStorage.getItem('phai-learn-hidden'))&&innerWidth>860)document.documentElement.classList.add('nav-hidden')}catch(e){}</script>";
    format!(
        "<!doctype html>\n<html lang=\"{code}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{full}</title>\n<link rel=\"icon\" href=\"../mark.svg\">\n<link rel=\"stylesheet\" href=\"../learn.css\">\n{head}\n<script src=\"../learn.js\" defer></script>\n</head>\n<body>\n<div class=\"layout\">\n{sidebar}<main>\n<button class=\"nav-open\" type=\"button\" title=\"{open}\" aria-label=\"{open}\">{ICON_OPEN}</button>\n{main}\n<p class=\"foot\">{foot}</p>\n</main>\n</div>\n</body>\n</html>\n",
        code = lang.code(),
        full = esc(&full),
        open = lang.t("เปิดเมนู", "Open the menu"),
        foot = lang.t(
            "ไผ่ (Phai) ให้เป็นวิทยาทาน: ใช้ เรียน และส่งต่อได้ฟรี · ตัวอย่างทุกอันในหน้านี้รันจริงบน Phai SQL และตรวจกับ SQLite ตอนสร้างหน้า",
            "Phai (bamboo), given as a gift of knowledge: free to use, learn from and pass on · every example on this page was run on Phai SQL and checked against SQLite when the page was made"
        ),
    )
}

fn strip_tags(s: &str) -> String {
    s.replace(['`', '*'], "")
}

const STYLE: &str = include_str!("learn/learn.css");
const SCRIPT: &str = include_str!("learn/learn.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reals_as_sqlite_writes_them() {
        assert_eq!(real(55.0), "55.0");
        assert_eq!(real(0.1 + 0.2), "0.3");
        assert_eq!(real(1.0 / 3.0), "0.333333333333333");
        assert_eq!(real(1e20), "1.0e+20");
        assert_eq!(real(-2.5), "-2.5");
    }

    #[test]
    fn statements_split() {
        let s = split_statements("BEGIN; UPDATE t SET a = ';'; -- x;\nCREATE TRIGGER r AFTER INSERT ON t BEGIN SELECT 1; END; ROLLBACK;");
        assert_eq!(s.len(), 4, "{s:?}");
        // A statement ending in Thai text (no char boundary three bytes from its end).
        assert_eq!(split_statements("SELECT 'กาแฟ' LIKE '%กาแฟ%'; SELECT 1").len(), 2);
    }
}

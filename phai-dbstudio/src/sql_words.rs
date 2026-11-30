//! What the SQL boxes offer as a word is typed (as SSMS's IntelliSense does): SQL's keywords and
//! functions, the database's tables and views, their columns - and after `table.` that table's
//! columns. The boxes are Phai Studio's code editor (`language = "sql"`), given these words.

use phai_data::Connection;
use phai_editor::lsp::Completion;
use phai_editor::view::word;
use windows::Win32::Foundation::HWND;

/// SQL's functions, offered with the keywords.
const FUNCTIONS: &[&str] = &[
    "abs", "avg", "coalesce", "count", "date", "datetime", "group_concat", "ifnull", "instr", "julianday", "length", "lower", "ltrim", "max", "min", "nullif", "printf", "random", "replace", "round", "rtrim", "strftime", "substr", "sum", "time", "total", "trim", "typeof", "upper",
];

/// At most this many tables have their columns read (each is a question to the database).
const MOST_TABLES: usize = 300;

/// A database's words: keywords and functions, its tables and views, their columns (each column
/// once); and each table's columns, for after `table.`.
#[derive(Clone, Default)]
pub struct Words {
    pub words: Vec<Completion>,
    pub members: Vec<(String, Vec<Completion>)>,
}

impl Words {
    /// The words of database `db` on connection `c`.
    pub fn of(c: &Connection, db: &str) -> Words {
        let mut words: Vec<Completion> = phai_editor::syntax::SQL_KEYWORDS.iter().map(|k| word(k, "keyword")).collect();
        words.extend(FUNCTIONS.iter().map(|f| word(f, "function")));
        let mut members = Vec::new();
        let mut columns: Vec<Completion> = Vec::new();
        for (name, view) in c.tables(db).unwrap_or_default().into_iter().take(MOST_TABLES) {
            words.push(word(&name, if view { "view" } else { "table" }));
            if let Ok(def) = c.table_def(db, &name) {
                let cols: Vec<Completion> = def.columns.iter().map(|col| word(&col.name, &format!("{} \u{00B7} {name}", col.ty))).collect();
                for col in &cols {
                    if !columns.iter().any(|x| x.label == col.label) {
                        columns.push(col.clone());
                    }
                }
                members.push((name, cols));
            }
        }
        words.extend(columns);
        Words { words, members }
    }

    /// Given to an SQL box.
    pub fn give(&self, sql_box: HWND) {
        phai_editor::view::set_words(sql_box, self.words.clone());
        phai_editor::view::set_members(sql_box, self.members.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file's tables and their columns among the words; each table's columns for `table.`.
    #[test]
    fn a_databases_tables_and_columns() {
        let path = crate::source::tests::scratch("words");
        let c = crate::source::file(&path, None);
        c.query(None, "CREATE TABLE orders (id INTEGER PRIMARY KEY, note TEXT); CREATE TABLE items (id INTEGER, qty INTEGER); CREATE VIEW big AS SELECT * FROM items WHERE qty > 5;").unwrap();
        let w = Words::of(&c, "main");
        let has = |label: &str, detail: &str| w.words.iter().any(|x| x.label == label && x.detail.starts_with(detail));
        assert!(has("SELECT", "keyword") && has("count", "function"));
        assert!(has("orders", "table") && has("items", "table") && has("big", "view"));
        assert!(has("note", "TEXT"), "a column");
        assert_eq!(w.words.iter().filter(|x| x.label == "id").count(), 1, "a column once");
        let orders = w.members.iter().find(|(n, _)| n == "orders").map(|(_, m)| m.iter().map(|x| x.label.clone()).collect::<Vec<_>>());
        assert_eq!(orders, Some(vec!["id".to_string(), "note".to_string()]));
        let _ = std::fs::remove_file(&path);
    }
}

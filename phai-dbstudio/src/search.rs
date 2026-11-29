//! The Search tab's query, as phpMyAdmin's table search builds one: a row a column, an operator
//! and a value; the rows with an operator chosen are joined with AND. Every value goes in as a
//! parameter (`?`, PostgreSQL's `$n`), never into the SQL's text, so nothing typed can change what
//! the statement does.

use phai_data::{Connection, Kind};

/// The operators, as the drop-down lists them.
pub const OPERATORS: [&str; 13] = ["=", "!=", "LIKE", "LIKE %...%", "NOT LIKE", ">", ">=", "<", "<=", "IN (...)", "BETWEEN", "IS NULL", "IS NOT NULL"];

/// One condition: a column, an operator from [`OPERATORS`], what was typed.
pub struct Condition<'a> {
    pub column: &'a str,
    pub operator: &'a str,
    pub value: &'a str,
}

/// The SELECT of `table` with the conditions given, at most `limit` rows, and its parameters.
/// An operator left empty means the column takes no part; one not in the list is an error.
/// The operator a value typed without one gets: a number column's equals it, any other column's
/// contains it - so typing a value is enough.
pub fn default_operator(ty: &str) -> &'static str {
    let t = ty.to_ascii_uppercase();
    if ["INT", "REAL", "FLOA", "DOUB", "NUM", "DEC", "SERIAL", "BIT"].iter().any(|x| t.contains(x)) { "=" } else { "LIKE %...%" }
}

pub fn sql(c: &Connection, db: &str, table: &str, conditions: &[Condition], limit: usize) -> Result<(String, Vec<Option<String>>), String> {
    let mut params: Vec<Option<String>> = Vec::new();
    let mark = |v: &str, params: &mut Vec<Option<String>>| {
        params.push(Some(v.to_string()));
        if c.kind == Kind::Postgres { format!("${}", params.len()) } else { "?".to_string() }
    };
    let mut wheres = Vec::new();
    for cond in conditions.iter().filter(|x| !x.operator.trim().is_empty()) {
        let col = c.q(cond.column);
        let v = cond.value.trim();
        let w = match cond.operator {
            "IS NULL" | "IS NOT NULL" => format!("{col} {}", cond.operator),
            "LIKE %...%" => {
                let m = mark(&format!("%{v}%"), &mut params);
                format!("{col} LIKE {m}")
            }
            "IN (...)" => {
                let items: Vec<String> = v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| mark(s, &mut params)).collect();
                if items.is_empty() {
                    return Err(format!("{}: IN needs values, a comma between them", cond.column));
                }
                format!("{col} IN ({})", items.join(", "))
            }
            "BETWEEN" => {
                let (a, b) = v.split_once(',').or_else(|| v.split_once(" AND ")).or_else(|| v.split_once(" and ")).ok_or_else(|| format!("{}: BETWEEN needs two values, a comma between them", cond.column))?;
                let (ma, mb) = (mark(a.trim(), &mut params), mark(b.trim(), &mut params));
                format!("{col} BETWEEN {ma} AND {mb}")
            }
            op if OPERATORS.contains(&op) => {
                let m = mark(v, &mut params);
                format!("{col} {op} {m}")
            }
            op => return Err(format!("{}: no operator {op}", cond.column)),
        };
        wheres.push(w);
    }
    let mut out = format!("SELECT * FROM {}", c.table_ref(db, table));
    if !wheres.is_empty() {
        out.push_str(&format!(" WHERE {}", wheres.join(" AND ")));
    }
    out.push_str(&format!(" LIMIT {limit}"));
    Ok((out, params))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::file;
    use crate::source::tests::scratch;

    fn cond<'a>(column: &'a str, operator: &'a str, value: &'a str) -> Condition<'a> {
        Condition { column, operator, value }
    }

    #[test]
    fn a_value_alone_gets_an_operator() {
        assert_eq!(default_operator("INTEGER"), "=");
        assert_eq!(default_operator("decimal(10,2)"), "=");
        assert_eq!(default_operator("TEXT"), "LIKE %...%");
        assert_eq!(default_operator("varchar(40)"), "LIKE %...%");
    }

    #[test]
    fn conditions_become_parameters() {
        let c = file("x.phdb", None);
        let (s, p) = sql(&c, "main", "p", &[cond("name", "LIKE %...%", "ปาก"), cond("price", "BETWEEN", "10, 20"), cond("id", "IN (...)", "1, 2,3"), cond("note", "IS NULL", "ignored"), cond("stock", "", "5")], 100).unwrap();
        assert_eq!(s, "SELECT * FROM \"p\" WHERE \"name\" LIKE ? AND \"price\" BETWEEN ? AND ? AND \"id\" IN (?, ?, ?) AND \"note\" IS NULL LIMIT 100");
        assert_eq!(p, ["%ปาก%", "10", "20", "1", "2", "3"].map(|x| Some(x.to_string())));
        let pg = Connection { kind: Kind::Postgres, ..Default::default() };
        assert_eq!(sql(&pg, "shop", "p", &[cond("a", "=", "1"), cond("b", ">", "2")], 5).unwrap().0, "SELECT * FROM \"p\" WHERE \"a\" = $1 AND \"b\" > $2 LIMIT 5");
        assert!(sql(&c, "main", "p", &[cond("a", "BETWEEN", "1")], 5).is_err());
        assert!(sql(&c, "main", "p", &[cond("a", "; DROP", "1")], 5).is_err());
    }

    /// The search run on a phai-sql file: a quote in a value is a value, not SQL.
    #[test]
    fn a_search_on_a_file() {
        let path = scratch("search");
        let c = file(&path, None);
        c.query(None, "CREATE TABLE p (id INTEGER PRIMARY KEY, name TEXT, price REAL); INSERT INTO p (name, price) VALUES ('ปากกา', 12), ('สมุด', 45), ('x'' OR 1=1 --', 1)").unwrap();
        let run = |conds: &[Condition]| {
            let (s, p) = sql(&c, "main", "p", conds, 100).unwrap();
            c.execute(None, &s, &p).unwrap().rows.into_iter().map(|r| r[1].clone()).collect::<Vec<_>>()
        };
        assert_eq!(run(&[cond("price", ">", "10")]), ["ปากกา", "สมุด"]);
        assert_eq!(run(&[cond("name", "LIKE %...%", "มุ")]), ["สมุด"]);
        assert_eq!(run(&[cond("name", "=", "x' OR 1=1 --")]), ["x' OR 1=1 --"]);
        assert_eq!(run(&[cond("id", "IN (...)", "1, 3")]).len(), 2);
        let _ = std::fs::remove_file(&path);
    }
}

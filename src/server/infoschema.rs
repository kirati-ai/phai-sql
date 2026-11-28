//! `information_schema`, as MySQL tools read it (stage 6): SCHEMATA, TABLES, COLUMNS,
//! STATISTICS, KEY_COLUMN_USAGE, TABLE_CONSTRAINTS, REFERENTIAL_CONSTRAINTS, VIEWS, TRIGGERS,
//! ROUTINES (empty), ENGINES, CHARACTER_SETS and COLLATIONS, with MySQL 8's column names.
//!
//! Made when a statement asks for it: the tables are filled, in a database in memory, from the
//! schemas of the served files, and the client's query runs there as it was written (so its
//! WHERE, joins and ORDER BY work as on any table). Numbers MySQL estimates (TABLE_ROWS,
//! DATA_LENGTH) are NULL: phai-sql doesn't keep estimates, and counting would read whole tables.

use std::path::Path;

use crate::database::Database;
use crate::error::Result;
use crate::schema::Affinity;
use crate::value::Value;

const TABLES: &str = "
CREATE TABLE SCHEMATA(CATALOG_NAME, SCHEMA_NAME, DEFAULT_CHARACTER_SET_NAME, DEFAULT_COLLATION_NAME, SQL_PATH, DEFAULT_ENCRYPTION);
CREATE TABLE TABLES(TABLE_CATALOG, TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, ENGINE, VERSION, ROW_FORMAT, TABLE_ROWS, AVG_ROW_LENGTH, DATA_LENGTH, MAX_DATA_LENGTH, INDEX_LENGTH, DATA_FREE, AUTO_INCREMENT, CREATE_TIME, UPDATE_TIME, CHECK_TIME, TABLE_COLLATION, CHECKSUM, CREATE_OPTIONS, TABLE_COMMENT);
CREATE TABLE COLUMNS(TABLE_CATALOG, TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, ORDINAL_POSITION, COLUMN_DEFAULT, IS_NULLABLE, DATA_TYPE, CHARACTER_MAXIMUM_LENGTH, CHARACTER_OCTET_LENGTH, NUMERIC_PRECISION, NUMERIC_SCALE, DATETIME_PRECISION, CHARACTER_SET_NAME, COLLATION_NAME, COLUMN_TYPE, COLUMN_KEY, EXTRA, PRIVILEGES, COLUMN_COMMENT, GENERATION_EXPRESSION, SRS_ID);
CREATE TABLE STATISTICS(TABLE_CATALOG, TABLE_SCHEMA, TABLE_NAME, NON_UNIQUE, INDEX_SCHEMA, INDEX_NAME, SEQ_IN_INDEX, COLUMN_NAME, COLLATION, CARDINALITY, SUB_PART, PACKED, NULLABLE, INDEX_TYPE, COMMENT, INDEX_COMMENT, IS_VISIBLE, EXPRESSION);
CREATE TABLE KEY_COLUMN_USAGE(CONSTRAINT_CATALOG, CONSTRAINT_SCHEMA, CONSTRAINT_NAME, TABLE_CATALOG, TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, ORDINAL_POSITION, POSITION_IN_UNIQUE_CONSTRAINT, REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME);
CREATE TABLE TABLE_CONSTRAINTS(CONSTRAINT_CATALOG, CONSTRAINT_SCHEMA, CONSTRAINT_NAME, TABLE_SCHEMA, TABLE_NAME, CONSTRAINT_TYPE, ENFORCED);
CREATE TABLE REFERENTIAL_CONSTRAINTS(CONSTRAINT_CATALOG, CONSTRAINT_SCHEMA, CONSTRAINT_NAME, UNIQUE_CONSTRAINT_CATALOG, UNIQUE_CONSTRAINT_SCHEMA, UNIQUE_CONSTRAINT_NAME, MATCH_OPTION, UPDATE_RULE, DELETE_RULE, TABLE_NAME, REFERENCED_TABLE_NAME);
CREATE TABLE VIEWS(TABLE_CATALOG, TABLE_SCHEMA, TABLE_NAME, VIEW_DEFINITION, CHECK_OPTION, IS_UPDATABLE, DEFINER, SECURITY_TYPE, CHARACTER_SET_CLIENT, COLLATION_CONNECTION);
CREATE TABLE TRIGGERS(TRIGGER_CATALOG, TRIGGER_SCHEMA, TRIGGER_NAME, EVENT_MANIPULATION, EVENT_OBJECT_CATALOG, EVENT_OBJECT_SCHEMA, EVENT_OBJECT_TABLE, ACTION_ORDER, ACTION_CONDITION, ACTION_STATEMENT, ACTION_ORIENTATION, ACTION_TIMING, ACTION_REFERENCE_OLD_TABLE, ACTION_REFERENCE_NEW_TABLE, ACTION_REFERENCE_OLD_ROW, ACTION_REFERENCE_NEW_ROW, CREATED, SQL_MODE, DEFINER, CHARACTER_SET_CLIENT, COLLATION_CONNECTION, DATABASE_COLLATION);
CREATE TABLE ROUTINES(SPECIFIC_NAME, ROUTINE_CATALOG, ROUTINE_SCHEMA, ROUTINE_NAME, ROUTINE_TYPE, DATA_TYPE, ROUTINE_BODY, ROUTINE_DEFINITION, EXTERNAL_NAME, PARAMETER_STYLE, IS_DETERMINISTIC, SQL_DATA_ACCESS, SECURITY_TYPE, CREATED, LAST_ALTERED, SQL_MODE, ROUTINE_COMMENT, DEFINER);
CREATE TABLE PARAMETERS(SPECIFIC_CATALOG, SPECIFIC_SCHEMA, SPECIFIC_NAME, ORDINAL_POSITION, PARAMETER_MODE, PARAMETER_NAME, DATA_TYPE, ROUTINE_TYPE);
CREATE TABLE EVENTS(EVENT_CATALOG, EVENT_SCHEMA, EVENT_NAME);
CREATE TABLE PARTITIONS(TABLE_CATALOG, TABLE_SCHEMA, TABLE_NAME, PARTITION_NAME);
CREATE TABLE FILES(FILE_ID, FILE_NAME, FILE_TYPE, TABLESPACE_NAME, TABLE_CATALOG, TABLE_SCHEMA, TABLE_NAME, LOGFILE_GROUP_NAME, LOGFILE_GROUP_NUMBER, ENGINE, FULLTEXT_KEYS, DELETED_ROWS, UPDATE_COUNT, FREE_EXTENTS, TOTAL_EXTENTS, EXTENT_SIZE, INITIAL_SIZE, MAXIMUM_SIZE, AUTOEXTEND_SIZE, CREATION_TIME, LAST_UPDATE_TIME, LAST_ACCESS_TIME, RECOVER_TIME, TRANSACTION_COUNTER, VERSION, ROW_FORMAT, TABLE_ROWS, AVG_ROW_LENGTH, DATA_LENGTH, MAX_DATA_LENGTH, INDEX_LENGTH, DATA_FREE, CREATE_TIME, UPDATE_TIME, CHECK_TIME, CHECKSUM, STATUS, EXTRA);
CREATE TABLE COLUMN_STATISTICS(SCHEMA_NAME, TABLE_NAME, COLUMN_NAME, HISTOGRAM);
CREATE TABLE ENGINES(ENGINE, SUPPORT, COMMENT, TRANSACTIONS, XA, SAVEPOINTS);
CREATE TABLE CHARACTER_SETS(CHARACTER_SET_NAME, DEFAULT_COLLATE_NAME, DESCRIPTION, MAXLEN);
CREATE TABLE COLLATIONS(COLLATION_NAME, CHARACTER_SET_NAME, ID, IS_DEFAULT, IS_COMPILED, SORTLEN, PAD_ATTRIBUTE);
INSERT INTO ENGINES VALUES ('InnoDB', 'DEFAULT', 'phai-sql: SQLite''s file format, transactional', 'YES', 'NO', 'YES');
INSERT INTO CHARACTER_SETS VALUES ('utf8mb4', 'utf8mb4_bin', 'UTF-8 Unicode', 4);
INSERT INTO COLLATIONS VALUES ('utf8mb4_bin', 'utf8mb4', 46, 'Yes', 'Yes', 1, 'NO PAD');
";

/// A declared type as MySQL's DATA_TYPE (the base word) and COLUMN_TYPE (all of it), and the
/// length in its parentheses.
fn types(decl: &str) -> (String, String, Option<i64>) {
    let full = if decl.trim().is_empty() { "blob".to_string() } else { decl.trim().to_ascii_lowercase() };
    let base = full.split(|c: char| c == '(' || c.is_whitespace()).next().unwrap_or("").to_string();
    let len = full.split_once('(').and_then(|(_, r)| r.split(|c| c == ')' || c == ',').next()).and_then(|n| n.trim().parse().ok());
    (base, full, len)
}

fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

/// Fills the tables for one served database.
fn add_schema(info: &Database, name: &str, db: &Database) -> Result<()> {
    let ins = |table: &str, vals: Vec<Value>| -> Result<()> {
        let marks = vec!["?"; vals.len()].join(", ");
        info.execute(&format!("INSERT INTO {table} VALUES ({marks})"), &vals).map(|_| ())
    };
    ins("SCHEMATA", vec![text("def"), text(name), text("utf8mb4"), text("utf8mb4_bin"), Value::Null, text("NO")])?;
    let indexes = db.indexes();
    for t in db.tables().iter().filter(|t| !t.name.to_ascii_lowercase().starts_with("sqlite_")) {
        let auto = t.sql.to_ascii_uppercase().contains("AUTOINCREMENT");
        ins("TABLES", vec![text("def"), text(name), text(&t.name), text("BASE TABLE"), text("InnoDB"), Value::Integer(10), text("Dynamic"), Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, text("utf8mb4_bin"), Value::Null, text(""), text("")])?;
        let own: Vec<_> = indexes.iter().filter(|i| i.table.eq_ignore_ascii_case(&t.name)).collect();
        let unique_first = |col: &str, unique: bool| own.iter().any(|ix| ix.sql.as_deref().is_none_or(|s| s.to_ascii_uppercase().contains("UNIQUE")) == unique && ix.columns.as_ref().and_then(|c| c.first()).is_some_and(|c| c.name.eq_ignore_ascii_case(col)));
        for (i, c) in t.columns.iter().enumerate() {
            let (base, full, len) = types(&c.decl_type);
            let pk = c.primary_key || t.primary_key.iter().any(|p| p.eq_ignore_ascii_case(&c.name));
            let key = if pk { "PRI" } else if unique_first(&c.name, true) { "UNI" } else if unique_first(&c.name, false) { "MUL" } else { "" };
            let extra = if Some(i) == t.rowid_alias && auto { "auto_increment" } else { "" };
            let is_text = c.affinity == Affinity::Text;
            let default = c.default.as_ref().map_or(Value::Null, |v| match v {
                Value::Integer(n) => text(&n.to_string()),
                Value::Real(r) => text(&super::proto::real_text(*r)),
                v => v.clone(),
            });
            let numeric = matches!(c.affinity, Affinity::Integer | Affinity::Real | Affinity::Numeric);
            ins(
                "COLUMNS",
                vec![
                    text("def"),
                    text(name),
                    text(&t.name),
                    text(&c.name),
                    Value::Integer(i as i64 + 1),
                    default,
                    text(if c.not_null || pk { "NO" } else { "YES" }),
                    text(&base),
                    if is_text { len.map_or(Value::Null, Value::Integer) } else { Value::Null },
                    if is_text { len.map_or(Value::Null, |n| Value::Integer(n * 4)) } else { Value::Null },
                    if numeric { Value::Integer(if c.affinity == Affinity::Integer { 19 } else { 22 }) } else { Value::Null },
                    if c.affinity == Affinity::Integer { Value::Integer(0) } else { Value::Null },
                    Value::Null,
                    if is_text { text("utf8mb4") } else { Value::Null },
                    if is_text { text("utf8mb4_bin") } else { Value::Null },
                    text(&full),
                    text(key),
                    text(extra),
                    text("select,insert,update,references"),
                    text(""),
                    text(c.generated_expr.as_deref().unwrap_or("")),
                    Value::Null,
                ],
            )?;
        }
        // The primary key and the indexes.
        let add_index = |iname: &str, unique: bool, cols: Vec<String>| -> Result<()> {
            for (k, col) in cols.iter().enumerate() {
                let nullable = t.columns.iter().find(|x| x.name.eq_ignore_ascii_case(col)).is_some_and(|x| !x.not_null && !x.primary_key);
                ins("STATISTICS", vec![text("def"), text(name), text(&t.name), Value::Integer(i64::from(!unique)), text(name), text(iname), Value::Integer(k as i64 + 1), text(col), text("A"), Value::Null, Value::Null, Value::Null, text(if nullable { "YES" } else { "" }), text("BTREE"), text(""), text(""), text("YES"), Value::Null])?;
                if unique {
                    ins("KEY_COLUMN_USAGE", vec![text("def"), text(name), text(iname), text("def"), text(name), text(&t.name), text(col), Value::Integer(k as i64 + 1), Value::Null, Value::Null, Value::Null, Value::Null])?;
                }
            }
            if unique {
                ins("TABLE_CONSTRAINTS", vec![text("def"), text(name), text(iname), text(name), text(&t.name), text(if iname == "PRIMARY" { "PRIMARY KEY" } else { "UNIQUE" }), text("YES")])?;
            }
            Ok(())
        };
        if !t.primary_key.is_empty() {
            add_index("PRIMARY", true, t.primary_key.clone())?;
        } else if let Some(a) = t.rowid_alias {
            add_index("PRIMARY", true, vec![t.columns[a].name.clone()])?;
        }
        for ix in &own {
            let unique = ix.sql.as_deref().is_none_or(|s| s.to_ascii_uppercase().contains("UNIQUE"));
            // SQLite's own index for the PRIMARY KEY is that key, already given.
            let cols: Vec<String> = ix.columns.iter().flatten().map(|c| c.name.clone()).collect();
            if ix.sql.is_none() && cols.iter().map(|c| c.to_ascii_lowercase()).eq(t.primary_key.iter().map(|c| c.to_ascii_lowercase())) {
                continue;
            }
            add_index(&ix.name, unique, cols)?;
        }
        // Foreign keys.
        for (n, fk) in t.foreign_keys.iter().enumerate() {
            let cname = format!("{}_ibfk_{}", t.name, n + 1);
            let to: Vec<String> = if fk.parent_columns.is_empty() { db.table(&fk.parent).map(|p| p.primary_key.clone()).unwrap_or_default() } else { fk.parent_columns.clone() };
            for (k, from) in fk.columns.iter().enumerate() {
                let target = to.get(k).cloned().unwrap_or_default();
                ins("KEY_COLUMN_USAGE", vec![text("def"), text(name), text(&cname), text("def"), text(name), text(&t.name), text(from), Value::Integer(k as i64 + 1), Value::Integer(k as i64 + 1), text(name), text(&fk.parent), text(&target)])?;
            }
            ins("TABLE_CONSTRAINTS", vec![text("def"), text(name), text(&cname), text(name), text(&t.name), text("FOREIGN KEY"), text("YES")])?;
            let rule = |a: &crate::schema::FkAction| format!("{a:?}").to_ascii_uppercase().replace("SETNULL", "SET NULL").replace("SETDEFAULT", "SET DEFAULT").replace("NOACTION", "NO ACTION");
            ins("REFERENTIAL_CONSTRAINTS", vec![text("def"), text(name), text(&cname), text("def"), text(name), text("PRIMARY"), text("NONE"), text(&rule(&fk.on_update)), text(&rule(&fk.on_delete)), text(&t.name), text(&fk.parent)])?;
        }
    }
    for v in db.views() {
        ins("TABLES", vec![text("def"), text(name), text(&v.name), text("VIEW"), Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, Value::Null, text("VIEW")])?;
        ins("VIEWS", vec![text("def"), text(name), text(&v.name), text(&v.sql), text("NONE"), text("NO"), text("root@%"), text("DEFINER"), text("utf8mb4"), text("utf8mb4_bin")])?;
    }
    Ok(())
}

/// information_schema for the served folder (each `.phdb`, the private ones aside).
pub(crate) fn build(dir: &Path) -> Result<Database> {
    let info = Database::in_memory()?;
    info.execute(TABLES, &[])?;
    let mut names: Vec<String> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".phdb")).map(str::to_string)).filter(|n| !n.starts_with('_')).collect();
    names.sort();
    info.execute("INSERT INTO SCHEMATA VALUES ('def', 'information_schema', 'utf8mb3', 'utf8mb3_general_ci', NULL, 'NO')", &[])?;
    for n in names {
        // A file that can't be read (encrypted, damaged) is left out rather than failing the query.
        if let Ok(db) = Database::open(dir.join(format!("{n}.phdb"))) {
            add_schema(&info, &n, &db)?;
        }
    }
    Ok(info)
}

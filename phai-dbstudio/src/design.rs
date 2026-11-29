//! A table's design in three grids - its columns (name, data type, nulls, primary key, auto
//! number, default), its indexes and its foreign keys - read and written the same way wherever
//! they are: in the Table Designer window (a new table) and on a table's Structure tab, where an
//! existing table is changed in place, as phpMyAdmin's Structure tab changes it.

use phai_data::schema::{types_for, ColDef, FkDef, IndexDef, TableDef};
use phai_data::{Connection, Kind};
use phai_ui::ctl::Grid;
use phai_ui::grid::{grid_tagged_rows, truthy, Editor};
use phai_ui::prelude::*;

pub fn yes(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

/// `a, b` as its names.
pub fn names(list: &str) -> Vec<String> {
    list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// The grids' editors: data types in the database's own words, foreign keys pointing at its
/// tables.
pub fn set_editors(columns: Grid, fkeys: Grid, kind: Kind, tables: &[String]) {
    let mut c = columns.column(1);
    c.editor = Editor::Combo(types_for(kind).iter().map(|s| s.to_string()).collect());
    columns.set_column(1, c);
    let mut c = fkeys.column(2);
    c.editor = Editor::Combo(tables.to_vec());
    fkeys.set_column(2, c);
}

/// The grids filled from `d` (each column's row tagged with its place, so a moved or renamed
/// column is still known by the name it had).
pub fn fill(columns: Grid, indexes: Grid, fkeys: Grid, d: &TableDef) {
    let cols: Vec<Vec<String>> = d.columns.iter().map(|c| vec![c.name.clone(), c.ty.clone(), yes(c.nullable).into(), yes(c.pk).into(), yes(c.auto).into(), c.default.clone()]).collect();
    columns.fill(&cols);
    let idx: Vec<Vec<String>> = d.indexes.iter().map(|i| vec![i.name.clone(), i.columns.join(", "), yes(i.unique).into()]).collect();
    indexes.fill(&idx);
    let fks: Vec<Vec<String>> = d.fkeys.iter().map(|f| vec![f.name.clone(), f.columns.join(", "), f.ref_table.clone(), f.ref_columns.join(", "), f.on_delete.clone(), f.on_update.clone()]).collect();
    fkeys.fill(&fks);
}

/// The design the grids say, named `name`. A column keeps the name it had in `old` (`was`) by its
/// row's tag, wherever the row has moved.
pub fn read(columns: Grid, indexes: Grid, fkeys: Grid, name: &str, old: Option<&TableDef>) -> TableDef {
    let old_cols = old.map(|o| o.columns.as_slice()).unwrap_or_default();
    let cols = grid_tagged_rows(columns.hwnd())
        .into_iter()
        .filter(|(_, r)| !r[0].trim().is_empty())
        .map(|(tag, r)| ColDef {
            name: r[0].trim().to_string(),
            ty: r[1].trim().to_string(),
            nullable: truthy(&r[2]),
            pk: truthy(&r[3]),
            auto: truthy(&r[4]),
            default: r[5].trim().to_string(),
            was: tag.checked_sub(1).and_then(|i| old_cols.get(i)).map(|c| c.name.clone()),
        })
        .collect();
    let idx = indexes.rows().into_iter().filter(|r| !r[0].trim().is_empty()).map(|r| IndexDef { name: r[0].trim().to_string(), columns: names(&r[1]), unique: truthy(&r[2]) }).collect();
    let fks = fkeys
        .rows()
        .into_iter()
        .filter(|r| !r[0].trim().is_empty())
        .map(|r| FkDef { name: r[0].trim().to_string(), columns: names(&r[1]), ref_table: r[2].trim().to_string(), ref_columns: names(&r[3]), on_delete: r[4].trim().to_string(), on_update: r[5].trim().to_string() })
        .collect();
    TableDef { name: name.trim().to_string(), columns: cols, indexes: idx, fkeys: fks, pk_name: old.map(|o| o.pk_name.clone()).unwrap_or_default() }
}

/// What is wrong with a design before it can be saved.
pub fn problem(d: &TableDef) -> Option<String> {
    if d.name.is_empty() {
        return Some(t("A table needs a name").to_string());
    }
    if d.columns.is_empty() {
        return Some(t("A table needs at least one column").to_string());
    }
    for (i, c) in d.columns.iter().enumerate() {
        if c.ty.is_empty() {
            return Some(tf("{0} has no data type", &[&c.name]));
        }
        if d.columns[..i].iter().any(|o| o.name.eq_ignore_ascii_case(&c.name)) {
            return Some(tf("Two columns are named {0}", &[&c.name]));
        }
    }
    let known = |n: &String| d.columns.iter().any(|c| c.name.eq_ignore_ascii_case(n));
    for i in &d.indexes {
        if let Some(n) = i.columns.iter().find(|n| !known(n)) {
            return Some(tf("Index {0} names {1}, which is not a column", &[&i.name, n]));
        }
        if i.columns.is_empty() {
            return Some(tf("Index {0} has no columns", &[&i.name]));
        }
    }
    for f in &d.fkeys {
        if let Some(n) = f.columns.iter().find(|n| !known(n)) {
            return Some(tf("Foreign key {0} names {1}, which is not a column", &[&f.name, n]));
        }
        if f.ref_table.is_empty() || f.columns.is_empty() || f.columns.len() != f.ref_columns.len() {
            return Some(tf("Foreign key {0} needs as many referenced columns as columns", &[&f.name]));
        }
    }
    None
}

/// The script that makes the design so, or why there is none.
pub fn script(conn: &Connection, database: &str, old: Option<&TableDef>, d: &TableDef) -> Result<Vec<String>, String> {
    if let Some(p) = problem(d) {
        return Err(p);
    }
    Ok(conn.design_script(database, old, d))
}

/// A script as it is shown: each statement with its `;`, a blank line between, Windows' line ends.
pub fn script_text(script: &Result<Vec<String>, String>) -> String {
    let text = match script {
        Err(e) => format!("-- {e}"),
        Ok(s) if s.is_empty() => format!("-- {}", t("No changes")),
        Ok(s) => s.iter().map(|x| format!("{x};")).collect::<Vec<_>>().join("\n\n"),
    };
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// What a script says in a line: its problem, no changes, or how many statements it runs.
pub fn script_summary(script: &Result<Vec<String>, String>) -> String {
    match script {
        Err(e) => e.clone(),
        Ok(s) if s.is_empty() => t("No changes").to_string(),
        Ok(s) => tf("{0} statement(s) to run", &[&s.len()]),
    }
}

/// The script makes the table anew (a file's table can only add and rename columns in place).
pub fn rebuilds(script: &[String]) -> bool {
    script.iter().any(|s| s.starts_with("CREATE TABLE \"_phai_new_"))
}

/// A name not in the grid's first column yet: `column1`, `column2` ...
pub fn fresh(grid: Grid, stem: &str) -> String {
    let taken: Vec<String> = grid.rows().into_iter().map(|r| r[0].to_lowercase()).collect();
    (1..).map(|n| format!("{stem}{n}")).find(|n| !taken.contains(n)).unwrap_or_default()
}

/// A new column's data type: the database's text type.
pub fn text_type(kind: Kind) -> &'static str {
    types_for(kind).iter().find(|t| t.to_lowercase().contains("char") || t.eq_ignore_ascii_case("TEXT")).copied().unwrap_or("TEXT")
}

/// A row added at the bottom and chosen.
pub fn add_row(grid: Grid, cells: &[&str]) {
    grid.rows_add(cells);
    grid.select_row(grid.rows_count() - 1);
}

/// The chosen row removed, the one after it chosen. Whether there was one.
pub fn remove_row(grid: Grid) -> bool {
    let Some(r) = grid.selected_row() else { return false };
    grid.rows_remove_at(r);
    if grid.rows_count() > 0 {
        grid.select_row(r.min(grid.rows_count() - 1));
    }
    true
}

/// The chosen row moved up (`by` -1) or down (1). Whether it moved.
pub fn move_row(grid: Grid, by: isize) -> bool {
    let Some(r) = grid.selected_row() else { return false };
    let to = r as isize + by;
    if to < 0 || to as usize >= grid.rows_count() {
        return false;
    }
    grid.rows_swap(r, to as usize);
    grid.select_row(to as usize);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, ty: &str) -> ColDef {
        ColDef { name: name.into(), ty: ty.into(), ..Default::default() }
    }

    #[test]
    fn a_design_with_a_mistake_is_not_saved() {
        let mut d = TableDef { name: "t".into(), columns: vec![col("a", "TEXT"), col("b", "INTEGER")], ..Default::default() };
        assert_eq!(problem(&d), None);
        d.columns.push(col("A", "TEXT"));
        assert_eq!(problem(&d).as_deref(), Some("Two columns are named A"));
        d.columns.pop();
        d.columns[1].ty.clear();
        assert_eq!(problem(&d).as_deref(), Some("b has no data type"));
        d.columns[1].ty = "INTEGER".into();
        d.indexes = vec![IndexDef { name: "ix".into(), columns: vec!["c".into()], unique: false }];
        assert_eq!(problem(&d).as_deref(), Some("Index ix names c, which is not a column"));
        d.indexes.clear();
        d.fkeys = vec![FkDef { name: "fk".into(), columns: vec!["a".into(), "b".into()], ref_table: "p".into(), ref_columns: vec!["id".into()], ..Default::default() }];
        assert_eq!(problem(&d).as_deref(), Some("Foreign key fk needs as many referenced columns as columns"));
    }

    #[test]
    fn names_are_split_at_commas() {
        assert_eq!(names(" a, b ,,c "), ["a", "b", "c"]);
    }
}

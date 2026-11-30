//! Review step 4c (Fable, 2026-11-30: the query engine): each difference it confirmed against
//! SQLite 3.54.1 outside the window functions (those are in review_4c_window.rs), here so it
//! stays fixed.

mod common;
use common::Pair;

const S1: &str = "
create table t1(a integer primary key, b, c text, d real);
insert into t1 values(1,1,'1',1.0),(2,null,'b',2.5),(3,'3','B',null),(4,2,null,2),(5,'x','x',-1),(6,2.0,'2',2.0),(7,null,null,null);
create table t2(x int, y text collate nocase, z);
insert into t2 values(1,'B',x'31'),(2,'b','2'),(null,'X',null),(2,null,2.0),(3,'c','3'),(1,'1',1);
create table t3(p numeric, q blob, r text collate rtrim);
insert into t3 values('1','1','x '),(2,2,'x'),(null,null,null),('abc','B','b  '),(2.0,'2','B');
create index t2x on t2(x); create index t1c on t1(c);
create table t5(u text primary key, v int, w) without rowid;
insert into t5 values('1',1,1),('b',2,2),('zz',3,3),('2',4,4),('q',5,5);
";

fn all(name: &str, queries: &[&str]) {
    let p = Pair::new(name);
    p.run(S1);
    for q in queries {
        p.same(q);
    }
    p.finish();
}

fn errors(name: &str, stmts: &[&str]) {
    let p = Pair::new(name);
    p.run(S1);
    for s in stmts {
        p.run(s);
    }
    p.finish();
}

/// 1: the right table of a RIGHT or FULL JOIN being WITHOUT ROWID: its matched rows known by
/// their place in the scan, not by a rowid it hasn't got.
#[test]
fn right_join_without_rowid() {
    all("r4c-1", &[
        "select a,u from t1 right join t5 on u=c order by u",
        "select a,u from t1 full join t5 on u=c order by a,u",
        "select count(*) from t5 left join t1 on u=c",
        "select v,a from t5 right join t1 on u=c order by a",
    ]);
}

/// 2: a WHERE term used to seek the right table of a RIGHT JOIN still applies to its unmatched
/// rows.
#[test]
fn right_join_where_on_unmatched() {
    all("r4c-2", &[
        "select t2.x,t1.a from t2 right join t1 on t2.x=t1.a+1 where t1.a=2",
        "select t1.a,t2.x from t1 right join t2 on 1 where t1.a=t2.x order by 1,2",
        "select t2.x,t1.a from t2 full join t1 on t2.x=t1.a where t1.a between 2 and 4 order by 2,1",
    ]);
}

/// 3: a USING / NATURAL column named without its table: the right table's in a RIGHT JOIN,
/// coalesce() of both in a FULL JOIN, as SQLite's lookupName resolves it.
#[test]
fn using_with_right_and_full() {
    all("r4c-3", &[
        "select * from (select 1 a,2 b) full join (select 2 a,3 b) using(a) order by 1",
        "select * from (select 1 a,2 b) full join (select 2 a,3 b) using(a) where a=2",
        "select * from (select 1 a,2 b) right join (select 2 a,3 b) using(a)",
        "select a from (select 1 a,2 b) right join (select 3 a,3 b) using(a)",
        "select a, b from (select 1 a) natural full join (select 2 a, 5 b) order by 1",
        "select * from t1 full join (select 9 a, 1 e) using(a) order by a",
        "select a, typeof(a) from (select 1 a) full join (select 2 a) using(a) order by 1",
        "select * from (select 1 a) x right join (select 1 a union all select 4) y using(a) order by 1",
    ]);
}

/// Refused by phai-sql (Error::Unsupported), where SQLite gives an answer.
fn refused(stmts: &[&str]) {
    let db = phai_sql::Database::in_memory().unwrap();
    db.execute(S1, &[]).unwrap();
    for s in stmts {
        let e = db.query(s, &[]).map(|_| ()).unwrap_err().to_string();
        assert!(e.contains("not supported"), "{s}: {e}");
    }
}

/// 4: an aggregate whose arguments read only an outer query's columns belongs to that outer
/// query: not done yet, so refused rather than run as the subquery's own.
#[test]
fn outer_aggregate_in_subquery() {
    refused(&[
        "select (select max(o.a) from t2) from t1 o",
        "select b,(select count(*) from t2 where x=max(o.a)) from t1 o group by b order by 1",
    ]);
    // An aggregate of the subquery's own columns, or of both, or of none, is the subquery's.
    all("r4c-4", &[
        "select a, (select max(x) from t2 where x < o.a) from t1 o order by a",
        "select a, (select count(*) from t2 where x = o.a) from t1 o order by a",
        "select a, (select max(x + o.a) from t2) from t1 o order by a",
    ]);
}

/// 5: (a, b) [NOT] IN (SELECT ...) is unknown when no row matches and a row might.
#[test]
fn row_value_in_subquery_nulls() {
    all("r4c-5", &[
        "select a from t1 where (b,c) not in (select x,y from t2) order by a",
        "select a, (b,c) in (select x,y from t2), (b,c) not in (select x,y from t2) from t1 order by a",
        "select (1,null) in (select 1,2), (1,null) not in (select 1,2), (1,2) in (select 1,null union select 2,2), (null,null) in (select 1,2 where 0)",
        "select a from t1 where (c,b) in (select y,x from t2) order by a",
    ]);
    errors("r4c-5e", &["select (1,2) in (select 1)", "select (1,2) in (select 1,2,3)"]);
}

/// 8: min() and max() as aggregates give their value without its column's affinity.
#[test]
fn minmax_aggregate_affinity() {
    all("r4c-8", &[
        "select max(x)='3', min(x)='1' from t2",
        "select a from t1 where b in (select max(x) from t2)",
        "select (select max(x) from t2) = '3'",
    ]);
}

/// 9: an IN list compares with the left side's affinity alone.
#[test]
fn in_list_affinity() {
    all("r4c-9", &[
        "select x, '1' in (x,x), x in ('1', 2) from t2 order by rowid",
        "select c in (1, 2), b in ('1', '2') from t1 order by a",
    ]);
}

/// 10: a compound subquery's columns take their affinity from every arm (the first that has
/// one), as sqlite3SubqueryColumnTypes does.
#[test]
fn compound_subquery_affinity() {
    all("r4c-10", &[
        "select a from t1,(select 99 m union select x from t2) where b=m order by a",
        "select count(*) from t1 join (select x from t2 union all select 'q') on c=x",
        "select m, typeof(m) from (select 1 m union all select c from t1) where m = '1' order by 2",
    ]);
}

/// 11: a scalar subquery has no collation of its own in a comparison.
#[test]
fn scalar_subquery_collation() {
    all("r4c-11", &[
        "select c from t1 where (select y from t2 where rowid=2)=c order by c",
        "select y from t2 where (select c from t1 where a=3)=y order by y",
    ]);
}

/// 12: a compound's collation comes from the first arm that has one, later arms too.
#[test]
fn compound_later_arm_collation() {
    all("r4c-12", &[
        "select 'a' union select 'A' collate nocase",
        "select 'x  ' intersect select r from t3",
        "select 'b' except select y from t2",
    ]);
}

/// 13: queries SQLite runs that were refused.
#[test]
fn valid_queries_run() {
    all("r4c-13", &[
        "select * from (select a,a from t1 where a=1)",
        "select x from (select 1 x,2 x)",
        "with r(n) as (select m from s), s(m) as (select 1) select * from r",
        "select * from (select 1 a, 2 a)",
        "select * from (select 1 a, 2 a) where a=2",
        "select a from (select 1 a, 2 a) order by 1",
        "select (1,2) between (1,1) and (1,3), (1,2) not between (1,3) and (2,0)",
        "select case (1,2) when (1,2) then 'y' else 'n' end, case (b,c) when (1,'1') then 'one' end from t1 order by a",
    ]);
    errors("r4c-13e", &[
        "with r as (select * from s), s as (select * from r) select * from r",
    ]);
    // main.t1 is the table where a WITH names t1 too: the compiler can't tell them apart yet.
    refused(&["with t1(q) as (select 99) select * from main.t1 where a=1"]);
}

/// 14: scalar min(), max() and nullif() compare by their arguments' collation.
#[test]
fn scalar_function_collation() {
    all("r4c-14", &[
        "select nullif(y,'B'), min(y,'C'), max(y,'C') from t2 where rowid=2",
        "select nullif('a', 'A' collate nocase), max('a' collate nocase, 'A'), min('B', y) from t2 order by rowid",
    ]);
}

/// 15: the smaller differences outside the window functions.
#[test]
fn smaller_differences() {
    errors("r4c-15e", &[
        "select 1 from t1 having count(*)>3",
        "select b from t1 order by max(a)",
        "select sum(sum(a) over ()) from t1",
        "values(1,2),(3,4) limit 1",
        "select (1,2) < (select 1,2,3)",
        "select (1,2) in (select 1)",
        "select a from t1 order by 9",
        "select a from t1 group by 9",
        "select a from t1 order by 1, 0",
        "select a, b from t1 order by 1, 3",
        "select a from t1 union select b from t1 order by 2",
        "select a from t1 union select b from t1 order by 1, c",
        "select a from t1 group by a, 7",
        "select 1 from t1 having 1",
        "select a from t1 o where a = (select x from t2 limit 1 offset o.a)",
        "select a from t1 where a = (select max(o.a) from t2 limit o.a)",
        "with recursive r(n) as (select 1 union all select n+1 from r where n < (select max(n) from r)) select * from r",
        "select (1,2) = (select 1)",
        "select (1,2) = (select 1,2,3)",
        "values(1) order by 1",
        "select 1 union values(2) limit 1",
    ]);
    // Equal rows of a compound: which one stays (multiSelectByMerge).
    all("r4c-15", &[
        "select y from t2 union select 'zz'",
        "select b from t1 intersect select x from t2",
        "select 'a' collate nocase union select 'A'",
        "select y from t2 where rowid<=2 union all select 'zz' union select 'Z'",
        "select 2 union select 2.0",
        "select 2 union all select 2.0 union select 3",
        "select 2.0 intersect select 2",
        "select 'a' collate nocase union select 'A' except select 'b'",
        // (Not of t1.c: SQLite reads it through the index t1c, so its equal values come in
        // another order than phai-sql's rowid scan; which one stays follows that order.)
        "select y from t2 union select q from t3 order by 1",
        "select y from t2 except select q from t3 order by 1",
        "select q from t3 union select y from t2 order by 1",
        "select q from t3 intersect select y from t2 order by 1",
    ]);
}

//! SQL: the lexer, the parser for SQLite's dialect and the MySQL forms, functions, and the
//! planner and executor for SELECT (stage 2).

pub(crate) mod alter;
pub(crate) mod ast;
pub(crate) mod convert;
pub(crate) mod fpconv;
pub(crate) mod datetime;
pub(crate) mod dml;
pub(crate) mod exec;
pub(crate) mod fkey;
pub(crate) mod integrity;
pub(crate) mod joinorder;
pub(crate) mod func;
pub(crate) mod guard;
pub(crate) mod json;
pub(crate) mod lexer;
pub(crate) mod mysqlfn;
pub(crate) mod parser;
pub(crate) mod pragma;
pub(crate) mod printf;
pub(crate) mod spill;
pub(crate) mod tablecheck;
pub(crate) mod trigger;
pub(crate) mod vector;
pub(crate) mod window;

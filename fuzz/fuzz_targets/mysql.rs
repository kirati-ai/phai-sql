//! What phai-sql-server's clients send first: any text through the MySQL rewrite (byte 0 even),
//! any bytes as a prepared statement's parameters (odd). Errors, never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    phai_sql::server::fuzz_input(data);
});

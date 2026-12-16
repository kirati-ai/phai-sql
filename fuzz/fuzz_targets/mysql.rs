//! What phai-sql-server's clients send first: a stranger's handshake response (byte 0 is 2 mod
//! 4), any text through the MySQL rewrite (0 mod 4), any bytes as a prepared statement's
//! parameters (odd). Errors, never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    phai_sql::server::fuzz_input(data);
});

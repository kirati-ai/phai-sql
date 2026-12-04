//! TLS for phai-sql-server from PEM files, on every system: rustls for the protocol and RustCrypto
//! for the cryptography (rustls-rustcrypto), so it is Rust all through and the static Linux build
//! needs no C (the owner, 2026-12-04: "option 1"). Windows keeps SChannel for `--tls-pfx`
//! (src/server/tls.rs); this is `--tls-cert` / `--tls-key`, the files Let's Encrypt and most
//! servers keep (a certificate chain, then a PKCS #8, SEC1 or PKCS #1 key).
//!
//! As with SChannel, MySQL's protocol turns to TLS after the client's SSLRequest, and the
//! handshake is finished before anything else is read, so a client that cannot agree is told at
//! once. TLS 1.3 and 1.2, rustls's safe defaults: AEAD suites only (AES-GCM, ChaCha20-Poly1305),
//! ECDHE key exchange, no renegotiation, no compression.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

/// The server's certificate chain and key, made into rustls's configuration once and shared by
/// every connection.
pub struct Identity {
    config: Arc<ServerConfig>,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("pem_tls::Identity")
    }
}

fn bad(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl Identity {
    /// The chain from `cert` (the server's certificate first, then any intermediates) and the key
    /// from `key`; both PEM.
    pub fn from_pem_files(cert: &Path, key: &Path) -> io::Result<Identity> {
        let read = |p: &Path| std::fs::read(p).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", p.display())));
        Identity::from_pem(&read(cert)?, &read(key)?)
    }

    pub fn from_pem(cert: &[u8], key: &[u8]) -> io::Result<Identity> {
        let chain = CertificateDer::pem_slice_iter(cert).collect::<Result<Vec<_>, _>>().map_err(|e| bad(format!("the certificate file: {e}")))?;
        if chain.is_empty() {
            return Err(bad("the certificate file holds no certificate".into()));
        }
        let key = PrivateKeyDer::from_pem_slice(key).map_err(|e| bad(format!("the key file: {e}")))?;
        let config = ServerConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()
            .map_err(|e| bad(format!("TLS: {e}")))?
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .map_err(|e| bad(format!("the certificate and its key: {e}")))?;
        Ok(Identity { config: Arc::new(config) })
    }
}

/// rustls-rustcrypto's provider (a pre-release), with two of its gaps closed here (a review of
/// its source, 2026-12-04):
/// - no TLS 1.2 ChaCha20-Poly1305 suites: their decryption subtracts the tag's length from a
///   record before checking it is that long (src/aead/chacha20.rs:186), a panic in a build with
///   overflow checks (TLS 1.3's ChaCha20 checks first);
/// - AES-GCM keys used for at most 2^24 records (RFC 8446 5.5; rustls's own providers do the
///   same): the crate leaves the limit at u64::MAX, so rustls would never renew a long
///   connection's key (TLS 1.3 KeyUpdate) or end a TLS 1.2 one.
fn provider() -> rustls::crypto::CryptoProvider {
    use rustls::crypto::CipherSuiteCommon;
    use rustls::{SupportedCipherSuite, Tls12CipherSuite, Tls13CipherSuite};
    static SUITES: std::sync::OnceLock<Vec<SupportedCipherSuite>> = std::sync::OnceLock::new();
    let mut p = rustls_rustcrypto::provider();
    let suites = SUITES.get_or_init(|| {
        let limited = |c: &CipherSuiteCommon| {
            let name = c.suite.as_str().unwrap_or("");
            let gcm = name.contains("AES") && name.contains("GCM");
            CipherSuiteCommon { suite: c.suite, hash_provider: c.hash_provider, confidentiality_limit: if gcm { 1 << 24 } else { c.confidentiality_limit } }
        };
        p.cipher_suites
            .iter()
            .filter_map(|s| match *s {
                SupportedCipherSuite::Tls12(t) if t.common.suite.as_str().unwrap_or("").contains("CHACHA20") => None,
                SupportedCipherSuite::Tls12(t) => {
                    let t: &'static Tls12CipherSuite = Box::leak(Box::new(Tls12CipherSuite { common: limited(&t.common), prf_provider: t.prf_provider, kx: t.kx, sign: t.sign, aead_alg: t.aead_alg }));
                    Some(SupportedCipherSuite::Tls12(t))
                }
                SupportedCipherSuite::Tls13(t) => {
                    let t: &'static Tls13CipherSuite = Box::leak(Box::new(Tls13CipherSuite { common: limited(&t.common), hkdf_provider: t.hkdf_provider, aead_alg: t.aead_alg, quic: t.quic }));
                    Some(SupportedCipherSuite::Tls13(t))
                }
            })
            .collect()
    });
    p.cipher_suites = suites.clone();
    p
}

/// A connection inside TLS. Dropping it tells the client (close_notify), as SChannel's does.
pub struct TlsStream {
    s: StreamOwned<ServerConnection, TcpStream>,
}

/// The TLS handshake on `tcp`, finished before returning.
pub fn accept(id: &Identity, mut tcp: TcpStream) -> io::Result<TlsStream> {
    let mut conn = ServerConnection::new(Arc::clone(&id.config)).map_err(|e| io::Error::other(format!("TLS: {e}")))?;
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp)?;
    }
    Ok(TlsStream { s: StreamOwned::new(conn, tcp) })
}

impl TlsStream {
    pub fn get_ref(&self) -> &TcpStream {
        &self.s.sock
    }

    /// The protocol and cipher suite as MySQL's Ssl_version and Ssl_cipher give them ("TLSv1.3",
    /// and the suite's IANA name, as SChannel's path gives it).
    pub fn cipher(&self) -> (String, String) {
        let version = match self.s.conn.protocol_version() {
            Some(rustls::ProtocolVersion::TLSv1_3) => "TLSv1.3",
            Some(rustls::ProtocolVersion::TLSv1_2) => "TLSv1.2",
            _ => "",
        };
        let suite = self.s.conn.negotiated_cipher_suite().and_then(|s| s.suite().as_str()).unwrap_or("");
        // rustls names TLS 1.3's suites "TLS13_..."; IANA's names are "TLS_...".
        let suite = suite.strip_prefix("TLS13_").map_or_else(|| suite.to_string(), |r| format!("TLS_{r}"));
        (version.to_string(), suite)
    }
}

impl Read for TlsStream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self.s.read(b) {
            // A client that goes without close_notify (most MySQL clients just close): its end.
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
            r => r,
        }
    }
}

impl Write for TlsStream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.s.write(b)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.s.flush()
    }
}

impl Drop for TlsStream {
    fn drop(&mut self) {
        self.s.conn.send_close_notify();
        // Only written, never waited for an answer: the client may be gone already.
        while self.s.conn.wants_write() {
            if !matches!(self.s.conn.write_tls(&mut self.s.sock), Ok(n) if n > 0) {
                break;
            }
        }
    }
}

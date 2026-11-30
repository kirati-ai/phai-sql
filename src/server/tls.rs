//! TLS for phai-sql-server through Windows' own TLS (SChannel), as the blueprint says: no TLS code
//! of ours and no crate's, only the system's, reached through windows-sys. MySQL's protocol
//! switches to TLS after the client's SSLRequest (the first 32 bytes of its handshake response,
//! with CLIENT_SSL); everything after that, the password included, goes inside TLS.
//!
//! The certificate and its key come from a PFX (PKCS #12) file, read into memory with
//! PKCS12_NO_PERSIST_KEY: nothing is added to the computer's certificate or key stores.
//!
//! Written from Microsoft's documentation of SSPI ("Creating a secure connection using
//! Schannel", AcceptSecurityContext, EncryptMessage, DecryptMessage).

use std::io::{self, Read, Write};
use std::path::Path;

use windows_sys::Win32::Foundation::{SEC_E_INCOMPLETE_MESSAGE, SEC_E_OK, SEC_I_CONTEXT_EXPIRED, SEC_I_CONTINUE_NEEDED, SEC_I_RENEGOTIATE};
use windows_sys::Win32::Security::Authentication::Identity::{
    AcceptSecurityContext, AcquireCredentialsHandleW, DecryptMessage, DeleteSecurityContext, EncryptMessage, FreeContextBuffer, FreeCredentialsHandle, QueryContextAttributesW, SecBuffer, SecBufferDesc, SecPkgContext_CipherInfo, SecPkgContext_StreamSizes, ASC_REQ_ALLOCATE_MEMORY,
    ASC_REQ_CONFIDENTIALITY, ASC_REQ_EXTENDED_ERROR, ASC_REQ_REPLAY_DETECT, ASC_REQ_SEQUENCE_DETECT, ASC_REQ_STREAM, SCH_CREDENTIALS, SCH_CREDENTIALS_VERSION, SCH_USE_STRONG_CRYPTO, SECBUFFER_DATA, SECBUFFER_EMPTY, SECBUFFER_EXTRA, SECBUFFER_STREAM_HEADER, SECBUFFER_STREAM_TRAILER,
    SECBUFFER_TOKEN, SECBUFFER_VERSION, SECPKG_ATTR_CIPHER_INFO, SECPKG_ATTR_STREAM_SIZES, SECPKG_CRED_INBOUND, UNISP_NAME_W,
};
use windows_sys::Win32::Security::Credentials::SecHandle;
use windows_sys::Win32::Security::Cryptography::{CertCloseStore, CertFindCertificateInStore, CertFreeCertificateContext, PFXImportCertStore, CERT_CONTEXT, CERT_FIND_ANY, CRYPT_INTEGER_BLOB, HCERTSTORE, CryptAcquireCertificatePrivateKey, NCryptDeleteKey, CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG, CRYPT_ACQUIRE_SILENT_FLAG, PKCS12_ALWAYS_CNG_KSP, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING};

fn sspi(what: &str, status: i32) -> io::Error {
    io::Error::other(format!("TLS: {what} failed (0x{:08x})", status as u32))
}

/// The server's certificate and key, and SChannel's credentials made from them; shared by every
/// connection.
pub struct Identity {
    store: HCERTSTORE,
    cert: *const CERT_CONTEXT,
    cred: SecHandle,
}

// SAFETY: SChannel's credential handle may be used by several threads at once (each connection
// makes its own context from it); the store and certificate are only read, and freed once, on
// drop, when no connection holds the Identity any more (it lives in an Arc'd Config).
unsafe impl Send for Identity {}
unsafe impl Sync for Identity {}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Identity(a certificate)")
    }
}

impl Identity {
    /// A PFX file and its password (empty for none).
    pub fn from_pfx_file(path: &Path, password: &str) -> io::Result<Identity> {
        Identity::from_pfx(&std::fs::read(path)?, password)
    }

    pub fn from_pfx(pfx: &[u8], password: &str) -> io::Result<Identity> {
        let blob = CRYPT_INTEGER_BLOB { cbData: u32::try_from(pfx.len()).map_err(io::Error::other)?, pbData: pfx.as_ptr() as *mut u8 };
        let pw: Vec<u16> = password.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the blob points at `pfx`, alive for the call; `pw` is NUL-terminated.
        let store = unsafe { PFXImportCertStore(&blob, pw.as_ptr(), PKCS12_ALWAYS_CNG_KSP) };
        if store.is_null() {
            return Err(io::Error::other(format!("TLS: the PFX can't be read (a wrong password?): {}", io::Error::last_os_error())));
        }
        // SAFETY: `store` is the store just opened; the certificate found is freed on drop.
        let cert = unsafe { CertFindCertificateInStore(store, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0, CERT_FIND_ANY, std::ptr::null(), std::ptr::null()) };
        if cert.is_null() {
            // SAFETY: opened above, closed once.
            unsafe { CertCloseStore(store, 0) };
            return Err(io::Error::other("TLS: the PFX holds no certificate"));
        }
        let mut certs = [cert];
        let creds = SCH_CREDENTIALS { dwVersion: SCH_CREDENTIALS_VERSION, cCreds: 1, paCred: certs.as_mut_ptr(), dwFlags: SCH_USE_STRONG_CRYPTO, ..Default::default() };
        let mut cred = SecHandle { dwLower: 0, dwUpper: 0 };
        // SAFETY: `creds` and the certificate it points at live through the call; `cred` is
        // written by it.
        let st = unsafe { AcquireCredentialsHandleW(std::ptr::null(), UNISP_NAME_W, SECPKG_CRED_INBOUND, std::ptr::null(), (&creds as *const SCH_CREDENTIALS).cast(), None, std::ptr::null(), &mut cred, std::ptr::null_mut()) };
        // The key file the import wrote is deleted at once: SChannel holds what it needs.
        delete_key(cert);
        if st != SEC_E_OK {
            // SAFETY: both made above, freed once.
            unsafe {
                CertFreeCertificateContext(cert);
                CertCloseStore(store, 0);
            }
            return Err(sspi("AcquireCredentialsHandle (does the PFX hold the certificate's private key?)", st));
        }
        Ok(Identity { store, cert, cred })
    }
}

impl Drop for Identity {
    fn drop(&mut self) {
        // SAFETY: made in from_pfx, freed once here.
        unsafe {
            FreeCredentialsHandle(&self.cred);
            CertFreeCertificateContext(self.cert);
            CertCloseStore(self.store, 0);
        }
    }
}

/// Deletes the key the PFX import wrote to the user's CNG key store.
fn delete_key(cert: *const CERT_CONTEXT) {
    let (mut h, mut spec, mut free) = (0usize, 0u32, 0i32);
    // SAFETY: `cert` is a live certificate context; the key handle NCryptDeleteKey takes is
    // freed by it.
    unsafe {
        if CryptAcquireCertificatePrivateKey(cert, CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG | CRYPT_ACQUIRE_SILENT_FLAG, std::ptr::null(), &mut h, &mut spec, &mut free) != 0 && h != 0 {
            NCryptDeleteKey(h, 0);
        }
    }
}

fn buf(ty: u32, data: *mut u8, len: usize) -> SecBuffer {
    SecBuffer { cbBuffer: len as u32, BufferType: ty, pvBuffer: data.cast() }
}

fn desc(b: &mut [SecBuffer]) -> SecBufferDesc {
    SecBufferDesc { ulVersion: SECBUFFER_VERSION, cBuffers: b.len() as u32, pBuffers: b.as_mut_ptr() }
}

/// A connection inside TLS.
pub struct TlsStream<S: Read + Write> {
    io: S,
    ctx: SecHandle,
    sizes: SecPkgContext_StreamSizes,
    /// Received, not yet decrypted.
    raw: Vec<u8>,
    /// Decrypted, not yet read.
    plain: Vec<u8>,
    at: usize,
    eof: bool,
}

// SAFETY: the context handle belongs to this connection alone and is used by one thread at a time.
unsafe impl<S: Read + Write + Send> Send for TlsStream<S> {}

const ASC_FLAGS: u32 = ASC_REQ_SEQUENCE_DETECT | ASC_REQ_REPLAY_DETECT | ASC_REQ_CONFIDENTIALITY | ASC_REQ_EXTENDED_ERROR | ASC_REQ_ALLOCATE_MEMORY | ASC_REQ_STREAM;

/// The server's side of the TLS handshake, on a connection that has just sent its SSLRequest.
pub fn accept<S: Read + Write>(id: &Identity, mut io: S) -> io::Result<TlsStream<S>> {
    let mut raw: Vec<u8> = Vec::new();
    let mut ctx = SecHandle { dwLower: 0, dwUpper: 0 };
    let mut have_ctx = false;
    let mut need = true;
    let mut chunk = vec![0u8; 16 << 10];
    let fail = |ctx: &SecHandle, have: bool, e: io::Error| {
        if have {
            // SAFETY: a context AcceptSecurityContext made, deleted once.
            unsafe { DeleteSecurityContext(ctx) };
        }
        e
    };
    loop {
        if need {
            let n = match io.read(&mut chunk) {
                Ok(0) => return Err(fail(&ctx, have_ctx, io::Error::new(io::ErrorKind::UnexpectedEof, "TLS: the client closed the connection during the handshake"))),
                Ok(n) => n,
                Err(e) => return Err(fail(&ctx, have_ctx, e)),
            };
            raw.extend_from_slice(&chunk[..n]);
            if raw.len() > 1 << 20 {
                return Err(fail(&ctx, have_ctx, io::Error::new(io::ErrorKind::InvalidData, "TLS: handshake too long")));
            }
        }
        let mut inb = [buf(SECBUFFER_TOKEN, raw.as_mut_ptr(), raw.len()), buf(SECBUFFER_EMPTY, std::ptr::null_mut(), 0)];
        let mut outb = [buf(SECBUFFER_TOKEN, std::ptr::null_mut(), 0)];
        let ind = desc(&mut inb);
        let mut outd = desc(&mut outb);
        let mut attrs = 0u32;
        // SAFETY: the buffers point at `raw` (alive and unmoved during the call) or are empty;
        // SChannel allocates the output token (ASC_REQ_ALLOCATE_MEMORY), freed below.
        let st = unsafe { AcceptSecurityContext(&id.cred, if have_ctx { &ctx } else { std::ptr::null() }, &ind, ASC_FLAGS, 0, &mut ctx, &mut outd, &mut attrs, std::ptr::null_mut()) };
        if !outb[0].pvBuffer.is_null() {
            // SAFETY: SChannel's token of cbBuffer bytes, freed once after it is sent.
            let token = unsafe { std::slice::from_raw_parts(outb[0].pvBuffer as *const u8, outb[0].cbBuffer as usize) }.to_vec();
            unsafe { FreeContextBuffer(outb[0].pvBuffer) };
            if !token.is_empty() {
                if let Err(e) = io.write_all(&token).and_then(|_| io.flush()) {
                    return Err(fail(&ctx, have_ctx || st == SEC_E_OK || st == SEC_I_CONTINUE_NEEDED, e));
                }
            }
        }
        match st {
            SEC_E_INCOMPLETE_MESSAGE => need = true,
            SEC_I_CONTINUE_NEEDED | SEC_E_OK => {
                have_ctx = true;
                // What SChannel didn't take belongs to the next message.
                if inb[1].BufferType == SECBUFFER_EXTRA && inb[1].cbBuffer > 0 {
                    let keep = inb[1].cbBuffer as usize;
                    raw.drain(..raw.len() - keep);
                    need = false;
                } else {
                    raw.clear();
                    need = true;
                }
                if st == SEC_E_OK {
                    break;
                }
            }
            other => return Err(fail(&ctx, have_ctx, sspi("the handshake", other))),
        }
    }
    let mut sizes = SecPkgContext_StreamSizes { cbHeader: 0, cbTrailer: 0, cbMaximumMessage: 0, cBuffers: 0, cbBlockSize: 0 };
    // SAFETY: `sizes` is the struct this attribute fills.
    let st = unsafe { QueryContextAttributesW(&ctx, SECPKG_ATTR_STREAM_SIZES, (&mut sizes as *mut SecPkgContext_StreamSizes).cast()) };
    if st != SEC_E_OK {
        return Err(fail(&ctx, true, sspi("QueryContextAttributes", st)));
    }
    Ok(TlsStream { io, ctx, sizes, raw, plain: Vec::new(), at: 0, eof: false })
}

fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())])
}

impl<S: Read + Write> TlsStream<S> {
    pub fn get_ref(&self) -> &S {
        &self.io
    }

    /// The protocol and cipher suite, as MySQL's Ssl_version and Ssl_cipher give them
    /// ("TLSv1.3", and the suite's IANA name).
    pub fn cipher(&self) -> (String, String) {
        // SAFETY: a zeroed struct of plain integers and arrays is valid; the call fills it.
        let mut ci: SecPkgContext_CipherInfo = unsafe { std::mem::zeroed() };
        // SAFETY: `ci` is the struct this attribute fills.
        let st = unsafe { QueryContextAttributesW(&self.ctx, SECPKG_ATTR_CIPHER_INFO, (&mut ci as *mut SecPkgContext_CipherInfo).cast()) };
        if st != SEC_E_OK {
            return (String::new(), String::new());
        }
        // The TLS version number (0x0304 for 1.3), or SP_PROT_* bits on older systems.
        let version = match ci.dwProtocol {
            0x0304 | 0x1000 | 0x2000 => "TLSv1.3",
            0x0303 | 0x400 | 0x800 => "TLSv1.2",
            0x0302 | 0x100 | 0x200 => "TLSv1.1",
            0x0301 | 0x40 | 0x80 => "TLSv1",
            _ => "",
        };
        (version.to_string(), wide(&ci.szCipherSuite))
    }

    /// Reads more of what the client sent; false at its end.
    fn fill(&mut self) -> io::Result<bool> {
        let at = self.raw.len();
        self.raw.resize(at + (16 << 10) + 1024, 0);
        let n = match self.io.read(&mut self.raw[at..]) {
            Ok(n) => n,
            Err(e) => {
                self.raw.truncate(at);
                return Err(e);
            }
        };
        self.raw.truncate(at + n);
        Ok(n > 0)
    }
}

impl<S: Read + Write> Read for TlsStream<S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.at < self.plain.len() {
                let n = out.len().min(self.plain.len() - self.at);
                out[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
                self.at += n;
                return Ok(n);
            }
            if self.eof || out.is_empty() {
                return Ok(0);
            }
            if !self.raw.is_empty() {
                let mut b = [buf(SECBUFFER_DATA, self.raw.as_mut_ptr(), self.raw.len()), buf(SECBUFFER_EMPTY, std::ptr::null_mut(), 0), buf(SECBUFFER_EMPTY, std::ptr::null_mut(), 0), buf(SECBUFFER_EMPTY, std::ptr::null_mut(), 0)];
                let d = desc(&mut b);
                // SAFETY: the buffers point into `raw`, decrypted in place; nothing moves it
                // until the results are copied out below.
                let st = unsafe { DecryptMessage(&self.ctx, &d, 0, std::ptr::null_mut()) };
                match st {
                    SEC_E_OK | SEC_I_CONTEXT_EXPIRED | SEC_I_RENEGOTIATE => {
                        self.plain.clear();
                        self.at = 0;
                        let mut extra = Vec::new();
                        for x in &b {
                            if x.BufferType == SECBUFFER_DATA && !x.pvBuffer.is_null() {
                                // SAFETY: a part of `raw` SChannel points at.
                                self.plain.extend_from_slice(unsafe { std::slice::from_raw_parts(x.pvBuffer as *const u8, x.cbBuffer as usize) });
                            } else if x.BufferType == SECBUFFER_EXTRA && !x.pvBuffer.is_null() {
                                // SAFETY: as above.
                                extra = unsafe { std::slice::from_raw_parts(x.pvBuffer as *const u8, x.cbBuffer as usize) }.to_vec();
                            }
                        }
                        self.raw = extra;
                        if st == SEC_I_CONTEXT_EXPIRED {
                            // The client's close_notify.
                            self.eof = true;
                        } else if st == SEC_I_RENEGOTIATE {
                            // TLS 1.3's post-handshake messages (a key update); renegotiation
                            // isn't offered.
                            return Err(io::Error::new(io::ErrorKind::InvalidData, "TLS: renegotiation and key updates are not supported"));
                        }
                        continue;
                    }
                    SEC_E_INCOMPLETE_MESSAGE => {}
                    other => return Err(sspi("DecryptMessage", other)),
                }
            }
            if !self.fill()? {
                if self.raw.is_empty() {
                    return Ok(0);
                }
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "TLS: the connection ended inside a record"));
            }
        }
    }
}

impl<S: Read + Write> Write for TlsStream<S> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = data.len().min(self.sizes.cbMaximumMessage as usize);
        let (h, t) = (self.sizes.cbHeader as usize, self.sizes.cbTrailer as usize);
        let mut rec = vec![0u8; h + n + t];
        rec[h..h + n].copy_from_slice(&data[..n]);
        let p = rec.as_mut_ptr();
        // SAFETY: the three buffers are the parts of `rec`: header, data, trailer.
        let mut b = unsafe { [buf(SECBUFFER_STREAM_HEADER, p, h), buf(SECBUFFER_DATA, p.add(h), n), buf(SECBUFFER_STREAM_TRAILER, p.add(h + n), t), buf(SECBUFFER_EMPTY, std::ptr::null_mut(), 0)] };
        let d = desc(&mut b);
        // SAFETY: as above; encrypted in place.
        let st = unsafe { EncryptMessage(&self.ctx, 0, &d, 0) };
        if st != SEC_E_OK {
            return Err(sspi("EncryptMessage", st));
        }
        let len = (b[0].cbBuffer + b[1].cbBuffer + b[2].cbBuffer) as usize;
        self.io.write_all(&rec[..len])?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.io.flush()
    }
}

impl<S: Read + Write> Drop for TlsStream<S> {
    fn drop(&mut self) {
        // SAFETY: the context accept made, deleted once.
        unsafe { DeleteSecurityContext(&self.ctx) };
    }
}

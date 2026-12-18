// Written by build.py --release from dist/ (the files it offers are in public/files/): what the site offers.
// The release that is live: 0.2.0, put up on 2026-12-16.

/// One file to download.
pub struct File {
    pub file: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// The server's release: Windows, and Linux beside it when there is one.
pub struct Release {
    pub version: &'static str,
    pub date: &'static str,
    pub preview: bool,
    pub windows: File,
    pub linux: Option<File>,
    pub linux_arm64: Option<File>,
}

pub const RELEASE: Release = Release {
    version: "0.2.0",
    date: "2026-12-16",
    preview: true,
    windows: File { file: "phai-sql-0.2.0-windows-x64.zip", size: 3072498, sha256: "c0bbb8644dbd10d53740eb34734d4f0ee2a989d996781d71818db1180d0ac4fd" },
    linux: Some(File { file: "phai-sql-0.2.0-linux-x86_64.tar.gz", size: 3194531, sha256: "136dd70f57a7775021c28321eaadd60c22426f24ef4a632f08eea19349ac6d2f" }),
    linux_arm64: Some(File { file: "phai-sql-0.2.0-linux-aarch64.tar.gz", size: 2978316, sha256: "e988b064fda2e293dd3f1a0829e063ded8311902d210c4c9f1b513ba8f4aade0" }),
};

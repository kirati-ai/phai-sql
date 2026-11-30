//! The connections Phai Database Studio remembers between runs: `connections.txt` in
//! `%APPDATA%\Phai Database Studio` (or the folder `PHAI_DBSTUDIO_SETTINGS` names - for tests and
//! pictures), a line each as phai-data writes them. A password - a server's, or an encrypted
//! file's key - is kept encrypted by Windows (DPAPI): only this Windows user on this computer can
//! read it back. Files named on the command line are for that run only and are not written here.

use std::path::PathBuf;

use phai_data::Connection;

/// The folder the settings live in.
pub fn folder() -> PathBuf {
    if let Some(d) = std::env::var_os("PHAI_DBSTUDIO_SETTINGS") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Phai Database Studio")
}

fn file() -> PathBuf {
    folder().join("connections.txt")
}

/// The connections remembered; none when there is no file yet (or it can't be read).
pub fn load() -> Vec<Connection> {
    std::fs::read_to_string(file()).map(|t| phai_data::from_lines(&t)).unwrap_or_default()
}

/// `list` remembered in place of what was.
pub fn save(list: &[Connection]) -> Result<(), String> {
    std::fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
    std::fs::write(file(), phai_data::to_lines(list)).map_err(|e| e.to_string())
}

/// A setting of the window (`sidebar` = 280), from `settings.txt` beside the connections.
pub fn setting(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(folder().join("settings.txt")).ok()?;
    text.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == name).map(|(_, v)| v.trim().to_string()))
}

/// A setting remembered, the others kept.
pub fn set_setting(name: &str, value: &str) {
    set_settings(&[(name.to_string(), value.to_string())]);
}

/// Several settings remembered at once (Tools > Options), the others kept. A value is one line:
/// a line break in it is kept as a space.
pub fn set_settings(pairs: &[(String, String)]) {
    let path = folder().join("settings.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().filter(|l| l.split_once('=').is_none_or(|(k, _)| !pairs.iter().any(|(n, _)| k.trim() == n))).map(str::to_string).collect();
    lines.extend(pairs.iter().map(|(n, v)| format!("{n} = {}", v.replace(['\r', '\n'], " "))));
    let _ = std::fs::create_dir_all(folder());
    let _ = std::fs::write(path, lines.join("\n") + "\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with its key and a server with its password come back as they were; the file on
    /// disk does not hold either password in plain words.
    #[test]
    fn connections_come_back_and_passwords_are_not_in_plain_words() {
        let dir = std::env::temp_dir().join(format!("phai-dbstudio-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let list = vec![
            crate::source::file(r"C:\data\ร้าน.phdb", Some("ลับมาก secret")),
            Connection { kind: phai_data::Kind::MySql, host: "127.0.0.1".into(), port: 3307, user: "admin".into(), password: "pw-9876".into(), database: "shop".into(), ..Default::default() },
        ];
        let text = phai_data::to_lines(&list);
        std::fs::write(dir.join("connections.txt"), &text).unwrap();
        assert!(!text.contains("secret") && !text.contains("pw-9876"), "{text}");
        let back = phai_data::from_lines(&std::fs::read_to_string(dir.join("connections.txt")).unwrap());
        assert_eq!(back, list);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

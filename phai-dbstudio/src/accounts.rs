//! A server's user accounts, as phpMyAdmin's "User accounts" page manages them: who, from where
//! (this computer - `localhost` - or anywhere - `%`), and what rights. The statements are MySQL's
//! (CREATE USER, GRANT, REVOKE, ALTER USER, DROP USER), so they work on MySQL and MariaDB and on
//! phai-sql-server, whose rights are phai-sql's roles: everything (an owner) or reading the tables
//! granted. The accounts are read back from `mysql.user` and SHOW GRANTS.

use phai_data::Connection;

/// One account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    pub user: String,
    /// `localhost` (this computer only) or `%` (anywhere).
    pub host: String,
    /// Every right: ALL PRIVILEGES ON *.*.
    pub everything: bool,
    /// Tables it may read (SELECT): database and table.
    pub tables: Vec<(String, String)>,
}

/// `'text'` as a MySQL string.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}

fn ident(s: &str) -> String {
    format!("`{}`", s.replace('`', "``"))
}

impl Account {
    /// `'user'@'host'`.
    pub fn name(&self) -> String {
        format!("{}@{}", quote(&self.user), quote(&self.host))
    }

    /// Where it connects from, in words.
    pub fn place_words(&self) -> &'static str {
        if is_local(&self.host) {
            "This computer only (localhost)"
        } else if self.host == "%" {
            "Any computer (%)"
        } else {
            "Another host"
        }
    }

    /// Its rights, in words.
    pub fn rights_words(&self) -> String {
        if self.everything {
            "ALL PRIVILEGES".into()
        } else if self.tables.is_empty() {
            "USAGE (none)".into()
        } else {
            format!("SELECT on {}", self.tables.iter().map(|(d, t)| format!("{d}.{t}")).collect::<Vec<_>>().join(", "))
        }
    }
}

/// Whether a host means this computer.
pub fn is_local(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// The statements that make `new` so: a new account (`old` none, `password` given), or `old`
/// changed - a new password when one is given, rights granted and revoked to match.
pub fn statements(old: Option<&Account>, new: &Account, password: Option<&str>) -> Vec<String> {
    let name = new.name();
    let mut out = Vec::new();
    let empty = Account::default();
    let was = match old {
        None => {
            out.push(match password {
                Some(p) => format!("CREATE USER {name} IDENTIFIED BY {}", quote(p)),
                None => format!("CREATE USER {name}"),
            });
            &empty
        }
        Some(o) => {
            if let Some(p) = password {
                out.push(format!("ALTER USER {name} IDENTIFIED BY {}", quote(p)));
            }
            o
        }
    };
    if new.everything && !was.everything {
        out.push(format!("GRANT ALL PRIVILEGES ON *.* TO {name}"));
    }
    if !new.everything && was.everything {
        out.push(format!("REVOKE ALL PRIVILEGES ON *.* FROM {name}"));
    }
    if !new.everything {
        for (d, t) in was.tables.iter().filter(|x| !new.tables.contains(x)) {
            out.push(format!("REVOKE SELECT ON {}.{} FROM {name}", ident(d), ident(t)));
        }
        for (d, t) in new.tables.iter().filter(|x| !was.tables.contains(x) || was.everything) {
            out.push(format!("GRANT SELECT ON {}.{} TO {name}", ident(d), ident(t)));
        }
    }
    out
}

/// A name in a GRANT's text: `db`, "db" or db, unquoted.
fn unquote(s: &str) -> String {
    let s = s.trim();
    let inner = s.strip_prefix('`').and_then(|x| x.strip_suffix('`')).or_else(|| s.strip_prefix('"').and_then(|x| x.strip_suffix('"'))).unwrap_or(s);
    inner.replace("``", "`")
}

/// An account's rights from the lines SHOW GRANTS gives.
pub fn rights_from_grants(lines: &[String]) -> (bool, Vec<(String, String)>) {
    let mut everything = false;
    let mut tables = Vec::new();
    for l in lines {
        let up = l.to_ascii_uppercase();
        let Some(on) = up.find(" ON ") else { continue };
        let Some(to) = up.find(" TO ") else { continue };
        let privs = up["GRANT ".len().min(on)..on].trim().to_string();
        let target = l[on + 4..to].trim();
        // Every right: ALL PRIVILEGES - or MySQL 8's list of them, CREATE USER among them.
        if target == "*.*" && (privs.starts_with("ALL") || privs.contains("CREATE USER")) {
            everything = true;
        } else if privs.split(',').any(|p| p.trim() == "SELECT") {
            if let Some((d, t)) = target.split_once('.') {
                if t != "*" {
                    tables.push((unquote(d), unquote(t)));
                }
            }
        }
    }
    (everything, tables)
}

/// The accounts of the server `c` connects to.
pub fn list(c: &Connection) -> Result<Vec<Account>, String> {
    let users = c.query(None, "SELECT User, Host FROM mysql.user ORDER BY User, Host")?.rows;
    let mut out = Vec::new();
    for r in users {
        let (user, host) = (r[0].clone(), r[1].clone());
        let lines: Vec<String> = c.query(None, &format!("SHOW GRANTS FOR {}@{}", quote(&user), quote(&host))).map(|g| g.rows.into_iter().filter_map(|x| x.into_iter().next()).collect()).unwrap_or_default();
        let (everything, tables) = rights_from_grants(&lines);
        out.push(Account { user, host, everything, tables });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(user: &str, host: &str, everything: bool, tables: &[(&str, &str)]) -> Account {
        Account { user: user.into(), host: host.into(), everything, tables: tables.iter().map(|(d, t)| (d.to_string(), t.to_string())).collect() }
    }

    #[test]
    fn a_new_account_and_its_changes() {
        let new = acc("ploy", "localhost", false, &[("shop", "customer"), ("shop", "orders")]);
        assert_eq!(
            statements(None, &new, Some("it's-secret")),
            [
                "CREATE USER 'ploy'@'localhost' IDENTIFIED BY 'it''s-secret'",
                "GRANT SELECT ON `shop`.`customer` TO 'ploy'@'localhost'",
                "GRANT SELECT ON `shop`.`orders` TO 'ploy'@'localhost'",
            ]
        );
        // One table taken away, another given, no new password.
        let changed = acc("ploy", "localhost", false, &[("shop", "orders"), ("shop", "product")]);
        assert_eq!(statements(Some(&new), &changed, None), ["REVOKE SELECT ON `shop`.`customer` FROM 'ploy'@'localhost'", "GRANT SELECT ON `shop`.`product` TO 'ploy'@'localhost'"]);
        // Made an owner, then back.
        let owner = acc("ploy", "localhost", true, &[]);
        assert_eq!(statements(Some(&changed), &owner, Some("p2")), ["ALTER USER 'ploy'@'localhost' IDENTIFIED BY 'p2'", "GRANT ALL PRIVILEGES ON *.* TO 'ploy'@'localhost'"]);
        assert_eq!(statements(Some(&owner), &acc("ploy", "localhost", false, &[("shop", "orders")]), None), ["REVOKE ALL PRIVILEGES ON *.* FROM 'ploy'@'localhost'", "GRANT SELECT ON `shop`.`orders` TO 'ploy'@'localhost'"]);
    }

    /// The Users tab's statements against phai-sql-server itself, through phai-data's MySQL
    /// client: an account for this computer only, a table granted, read back from mysql.user and
    /// SHOW GRANTS, made an owner, then dropped.
    #[test]
    fn accounts_on_phai_sql_server() {
        let dir = std::env::temp_dir().join(format!("phai-dbstudio-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        phai_sql::server::set_password(&dir, "admin", "owner-pass-1").unwrap();
        let mut cfg = phai_sql::server::Config::new(&dir);
        cfg.addr = "127.0.0.1:0".parse().unwrap();
        let server = phai_sql::server::Server::bind(cfg).unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || server.run());
        let c = Connection { kind: phai_data::Kind::MySql, host: "127.0.0.1".into(), port, user: "admin".into(), password: "owner-pass-1".into(), ..Default::default() };
        c.query(None, "CREATE DATABASE shop").unwrap();
        c.query(Some("shop"), "CREATE TABLE items (id INT PRIMARY KEY, name VARCHAR(20))").unwrap();
        let new = acc("clerk", "localhost", false, &[("shop", "items")]);
        for st in statements(None, &new, Some("clerk-pass-1")) {
            c.query(None, &st).unwrap();
        }
        let list = list(&c).unwrap();
        let clerk = list.iter().find(|a| a.user == "clerk").unwrap();
        assert_eq!(clerk, &new);
        assert!(list.iter().find(|a| a.user == "admin").unwrap().everything);
        // The account logs in from this computer and reads what it was granted.
        let as_clerk = Connection { user: "clerk".into(), password: "clerk-pass-1".into(), ..c.clone() };
        assert_eq!(as_clerk.query(Some("shop"), "SELECT count(*) FROM items").unwrap().rows, vec![vec!["0".to_string()]]);
        for st in statements(Some(clerk), &acc("clerk", "localhost", true, &[]), None) {
            c.query(None, &st).unwrap();
        }
        assert!(list_of(&c, "clerk").everything);
        c.query(None, &format!("DROP USER {}", new.name())).unwrap();
        assert!(super::list(&c).unwrap().iter().all(|a| a.user != "clerk"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn list_of(c: &Connection, user: &str) -> Account {
        list(c).unwrap().into_iter().find(|a| a.user == user).unwrap()
    }

    #[test]
    fn rights_read_from_show_grants() {
        let lines = ["GRANT USAGE ON *.* TO `ploy`@`%`", "GRANT SELECT ON `shop`.`customer` TO `ploy`@`%`", "GRANT SELECT, INSERT ON `shop`.`orders` TO `ploy`@`%`"].map(String::from);
        assert_eq!(rights_from_grants(&lines), (false, vec![("shop".to_string(), "customer".to_string()), ("shop".to_string(), "orders".to_string())]));
        assert_eq!(rights_from_grants(&["GRANT ALL PRIVILEGES ON *.* TO `root`@`localhost` WITH GRANT OPTION".to_string()]), (true, vec![]));
        assert!(is_local("localhost") && is_local("127.0.0.1") && !is_local("%"));
    }
}

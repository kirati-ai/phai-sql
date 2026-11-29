//! User accounts through SQL, as MySQL's clients (phpMyAdmin's "User accounts") manage them, on
//! phai-sql's own model of rights (docs/blueprint.md, "Users and roles"): an `owner` may do
//! everything, an `ai` or `guest` user reads the tables granted to it and nothing else. So:
//!
//! - `CREATE USER u [IDENTIFIED BY 'p']`: a new user with the least rights (guest).
//! - `ALTER USER u IDENTIFIED BY 'p'`, `SET PASSWORD [FOR u] = 'p'`: a new password.
//! - `DROP USER u`: the user and its grants gone (not the last owner: nobody could manage the
//!   server after).
//! - `GRANT ALL PRIVILEGES ON *.* TO u`: an owner. `GRANT SELECT ON db.t TO u`: reads that table.
//!   `GRANT USAGE`: nothing. `REVOKE` undoes these.
//! - Any other right (per database, INSERT on a table, ...) has no counterpart here: refused,
//!   with what there is instead.
//!
//! A user connects from this computer only (`'u'@'localhost'`, also `127.0.0.1` and `::1`) or from
//! anywhere (`'u'@'%'`), as MySQL's accounts do; a user has one of the two here, so `'u'@'%'`
//! and `'u'@'localhost'` both at once are refused, as is any other host. A statement naming a
//! user with the other host finds no such account, as in MySQL. Only an owner may do any of this
//! (MySQL's CREATE USER privilege).

use std::path::Path;

use super::auth::{self, UserRole};
use super::mysql::{Tok, K};

/// An error as MySQL gives it: its number, SQLSTATE and message.
pub(crate) type Err = (u16, &'static str, String);

fn solid(t: &[Tok]) -> Vec<&Tok> {
    t.iter().filter(|x| x.k != K::Space).collect()
}

fn up(t: &Tok) -> String {
    t.t.to_ascii_uppercase()
}

/// A string or name token's text.
fn text(t: &Tok) -> String {
    match t.k {
        K::Str => t.t[1..t.t.len() - 1].replace("''", "'"),
        K::Name => t.t.trim_matches('"').replace("\"\"", "\""),
        _ => t.t.clone(),
    }
}

fn unsupported(what: &str) -> Err {
    (1235, "42000", format!("phai-sql doesn't support this: {what}. Rights here are roles: an owner has every right (GRANT ALL PRIVILEGES ON *.* TO u), an ai or guest user reads the tables granted to it (GRANT SELECT ON db.table TO u)"))
}

/// The account at `s[*i]` (`'u'@'h'`, `u@h`, `u`): the user's name and its host, `localhost` or
/// `%`.
fn account(s: &[&Tok], i: &mut usize) -> Result<(String, String), Err> {
    let t = s.get(*i).ok_or_else(|| (1064, "42000", "You have an error in your SQL syntax: an account is missing".to_string()))?;
    *i += 1;
    let (user, host) = if t.k == K::Word && t.t.contains('@') {
        let (u, h) = t.t.split_once('@').expect("has @");
        (u.to_string(), h.to_string())
    } else {
        let user = if t.k == K::Word && t.t.eq_ignore_ascii_case("CURRENT_USER") {
            if s.get(*i).is_some_and(|x| x.t == "(") && s.get(*i + 1).is_some_and(|x| x.t == ")") {
                *i += 2;
            }
            return Ok((String::new(), String::new()));
        } else {
            text(t)
        };
        if s.get(*i).is_some_and(|x| x.t == "@") {
            let h = s.get(*i + 1).map(|x| text(x)).unwrap_or_default();
            *i += 2;
            (user, h)
        } else {
            (user, "%".to_string())
        }
    };
    let host = if host == "%" || host.is_empty() {
        "%".to_string()
    } else if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1" {
        "localhost".to_string()
    } else {
        return Err(unsupported(&format!("a user bound to host '{host}' (a user here connects from this computer, 'localhost', or from anywhere, '%')")));
    };
    if user.is_empty() || user.len() > 32 {
        return Err((1470, "HY000", format!("String '{user}' is too long for user name (should be no longer than 32)")));
    }
    Ok((user, host))
}

/// The account `user`@`host` if there is one: a user with the other host is not it.
fn account_role(dir: &Path, user: &str, host: &str) -> Result<Option<UserRole>, Err> {
    match exists(dir, user)? {
        Some(r) if auth::host_of(dir, user).map_err(io)? == host => Ok(Some(r)),
        _ => Ok(None),
    }
}

/// `IDENTIFIED [WITH plugin] BY 'password'` at `s[*i]`, if there.
fn identified(s: &[&Tok], i: &mut usize) -> Result<Option<String>, Err> {
    if !s.get(*i).is_some_and(|x| up(x) == "IDENTIFIED") {
        return Ok(None);
    }
    *i += 1;
    if s.get(*i).is_some_and(|x| up(x) == "WITH") {
        let plugin = s.get(*i + 1).map(|x| text(x).to_ascii_lowercase()).unwrap_or_default();
        // Every user logs in with caching_sha2_password here (a client asking for
        // mysql_native_password is switched to it, as MySQL 8 does for its default).
        if !matches!(plugin.as_str(), "caching_sha2_password" | "mysql_native_password") {
            return Err(unsupported(&format!("the authentication plugin {plugin}")));
        }
        *i += 2;
    }
    if !s.get(*i).is_some_and(|x| up(x) == "BY") {
        return Err(unsupported("IDENTIFIED without BY 'password' (or AS a hash)"));
    }
    let p = s.get(*i + 1).filter(|x| x.k == K::Str).ok_or_else(|| (1064, "42000", "You have an error in your SQL syntax: IDENTIFIED BY needs a string".to_string()))?;
    *i += 2;
    Ok(Some(text(p)))
}

/// What may follow an account and changes nothing here: REQUIRE NONE, WITH MAX_... 0, PASSWORD
/// EXPIRE DEFAULT, ACCOUNT UNLOCK. Anything else is refused.
fn options(s: &[&Tok], mut i: usize) -> Result<(), Err> {
    while i < s.len() {
        let w = up(s[i]);
        match w.as_str() {
            "REQUIRE" if s.get(i + 1).is_some_and(|x| up(x) == "NONE") => i += 2,
            "WITH" => i += 1,
            "MAX_QUERIES_PER_HOUR" | "MAX_UPDATES_PER_HOUR" | "MAX_CONNECTIONS_PER_HOUR" | "MAX_USER_CONNECTIONS" if s.get(i + 1).is_some_and(|x| x.t == "0") => i += 2,
            "PASSWORD" if s.get(i + 1).is_some_and(|x| up(x) == "EXPIRE") && s.get(i + 2).is_some_and(|x| up(x) == "DEFAULT") => i += 3,
            "ACCOUNT" if s.get(i + 1).is_some_and(|x| up(x) == "UNLOCK") => i += 2,
            "," => i += 1,
            ";" => i += 1,
            _ => return Err(unsupported(&format!("{w} in an account's options"))),
        }
    }
    Ok(())
}

fn exists(dir: &Path, user: &str) -> Result<Option<UserRole>, Err> {
    auth::lookup(dir, user).map(|r| r.map(|(_, role)| role)).map_err(|e| (1105, "HY000", e.to_string()))
}

fn io(e: crate::error::Error) -> Err {
    (1105, "HY000", e.to_string())
}

/// No owner left after `user` stops being one: refused.
fn keeps_an_owner(dir: &Path, user: &str) -> Result<(), Err> {
    let owners = auth::all_users(dir).map_err(io)?.into_iter().filter(|(n, r)| *r == UserRole::Owner && n != user).count();
    if owners == 0 {
        return Err((1235, "42000", format!("phai-sql refuses this: it would leave no owner ('{user}' is the last one; make another owner first, GRANT ALL PRIVILEGES ON *.* TO ...)")));
    }
    Ok(())
}

/// A user statement run, if `st` is one: Ok(None) when it isn't (the caller goes on), Ok(Some(n))
/// with the rows it changed.
pub(crate) fn run(dir: &Path, me: &str, role: UserRole, db: Option<&str>, st: &[Tok]) -> Result<Option<u64>, Err> {
    let s = solid(st);
    let w = |i: usize| s.get(i).map(|x| up(x)).unwrap_or_default();
    let kind = match (w(0).as_str(), w(1).as_str()) {
        ("CREATE", "USER") | ("DROP", "USER") | ("ALTER", "USER") | ("RENAME", "USER") => w(0) + " USER",
        ("SET", "PASSWORD") => "SET PASSWORD".into(),
        ("GRANT", _) => "GRANT".into(),
        ("REVOKE", _) => "REVOKE".into(),
        _ => return Ok(None),
    };
    // Changing one's own password is everyone's; the rest is an owner's.
    let own_password = kind == "SET PASSWORD" && !s.iter().any(|x| up(x) == "FOR");
    if role != UserRole::Owner && !own_password {
        return Err((1227, "42000", "Access denied; you need (at least one of) the CREATE USER privilege(s) for this operation".into()));
    }
    let mut i;
    match kind.as_str() {
        "CREATE USER" => {
            i = 2;
            let if_not = w(2) == "IF" && w(3) == "NOT" && w(4) == "EXISTS";
            if if_not {
                i = 5;
            }
            let mut n = 0;
            loop {
                let (user, host) = account(&s, &mut i)?;
                let pw = identified(&s, &mut i)?.unwrap_or_default();
                if exists(dir, &user)?.is_some() {
                    let had = auth::host_of(dir, &user).map_err(io)?;
                    if had != host {
                        return Err(unsupported(&format!("'{user}'@'{host}' beside '{user}'@'{had}' (a user here has one host: '{had}')")));
                    }
                    if !if_not {
                        return Err((1396, "HY000", format!("Operation CREATE USER failed for '{user}'@'{host}'")));
                    }
                } else {
                    auth::set_user(dir, &user, &pw, Some(UserRole::Guest)).map_err(io)?;
                    auth::set_host(dir, &user, &host).map_err(io)?;
                    n += 1;
                }
                if s.get(i).is_some_and(|x| x.t == ",") {
                    i += 1;
                    continue;
                }
                break;
            }
            options(&s, i)?;
            Ok(Some(n))
        }
        "DROP USER" => {
            i = 2;
            let if_exists = w(2) == "IF" && w(3) == "EXISTS";
            if if_exists {
                i = 4;
            }
            let mut n = 0;
            loop {
                let (user, host) = account(&s, &mut i)?;
                match account_role(dir, &user, &host)? {
                    None if !if_exists => return Err((1396, "HY000", format!("Operation DROP USER failed for '{user}'@'{host}'"))),
                    None => {}
                    Some(r) => {
                        if r == UserRole::Owner {
                            keeps_an_owner(dir, &user)?;
                        }
                        auth::delete_user(dir, &user).map_err(io)?;
                        n += 1;
                    }
                }
                if s.get(i).is_some_and(|x| x.t == ",") {
                    i += 1;
                    continue;
                }
                break;
            }
            options(&s, i)?;
            Ok(Some(n))
        }
        "ALTER USER" => {
            i = 2;
            let if_exists = w(2) == "IF" && w(3) == "EXISTS";
            if if_exists {
                i = 4;
            }
            let (mut user, mut host) = account(&s, &mut i)?;
            if user.is_empty() {
                user = me.to_string();
                host = auth::host_of(dir, me).map_err(io)?;
            }
            let pw = identified(&s, &mut i)?;
            options(&s, i)?;
            if account_role(dir, &user, &host)?.is_none() {
                return if if_exists { Ok(Some(0)) } else { Err((1396, "HY000", format!("Operation ALTER USER failed for '{user}'@'{host}'"))) };
            }
            if let Some(pw) = pw {
                auth::set_user(dir, &user, &pw, None).map_err(io)?;
            }
            Ok(Some(0))
        }
        "SET PASSWORD" => {
            i = 2;
            let mut user = me.to_string();
            let mut host = auth::host_of(dir, me).map_err(io)?;
            if w(2) == "FOR" {
                i = 3;
                let (u, h) = account(&s, &mut i)?;
                if !u.is_empty() {
                    user = u;
                    host = h;
                }
            }
            if !s.get(i).is_some_and(|x| x.t == "=" || up(x) == "TO") {
                return Err((1064, "42000", "You have an error in your SQL syntax: SET PASSWORD needs = 'password'".into()));
            }
            let pw = s.get(i + 1).filter(|x| x.k == K::Str).map(|x| text(x)).ok_or_else(|| unsupported("SET PASSWORD to something other than a string"))?;
            if account_role(dir, &user, &host)?.is_none() {
                return Err((1133, "28000", format!("Can't find any matching row in the user table for '{user}'@'{host}'")));
            }
            auth::set_user(dir, &user, &pw, None).map_err(io)?;
            Ok(Some(0))
        }
        "RENAME USER" => Err(unsupported("RENAME USER (make the new user, grant it, then drop the old one)")),
        _ => {
            // GRANT / REVOKE privileges ON target TO / FROM accounts.
            let grant = kind == "GRANT";
            let on = s.iter().position(|x| up(x) == "ON");
            let to_at = s.iter().position(|x| up(x) == if grant { "TO" } else { "FROM" }).ok_or_else(|| (1064, "42000", format!("You have an error in your SQL syntax: {kind} needs {}", if grant { "TO" } else { "FROM" })))?;
            let privs: Vec<String> = s[1..on.unwrap_or(to_at)].iter().map(|x| up(x)).filter(|x| x != "," && x != "PRIVILEGES").collect();
            // REVOKE ALL PRIVILEGES, GRANT OPTION FROM u: everything.
            let revoke_all = !grant && on.is_none() && privs.first().is_some_and(|p| p == "ALL");
            let target: Vec<String> = match on {
                Some(o) => s[o + 1..to_at].iter().map(|x| text(x)).collect(),
                None if revoke_all => vec!["*".into(), ".".into(), "*".into()],
                None => return Err(unsupported(&format!("{kind} of a role"))),
            };
            let (tdb, ttable) = match target.as_slice() {
                [a, d, b] if d == "." => (a.clone(), b.clone()),
                [b] => (db.map(str::to_string).unwrap_or_default(), b.clone()),
                _ => return Err(unsupported(&format!("{kind} ON {}", target.join("")))),
            };
            i = to_at + 1;
            let mut users = Vec::new();
            loop {
                let (u, h) = account(&s, &mut i)?;
                users.push(if u.is_empty() { (me.to_string(), auth::host_of(dir, me).map_err(io)?) } else { (u, h) });
                if s.get(i).is_some_and(|x| x.t == ",") {
                    i += 1;
                    continue;
                }
                break;
            }
            // GRANT ... WITH GRANT OPTION, REQUIRE NONE, ...: only with ALL ON *.* (an owner grants anyway).
            let everything = privs.first().is_some_and(|p| p == "ALL") && tdb == "*" && ttable == "*";
            if grant && s.get(i).is_some_and(|x| up(x) == "WITH") && s.get(i + 1).is_some_and(|x| up(x) == "GRANT") {
                if !everything {
                    return Err(unsupported("WITH GRANT OPTION but with ALL PRIVILEGES ON *.*"));
                }
                i += 3;
            }
            options(&s, i)?;
            let mut n = 0;
            for (user, host) in users {
                let Some(urole) = account_role(dir, &user, &host)? else {
                    return Err(if grant { (1410, "42000", "You are not allowed to create a user with GRANT".into()) } else { (1141, "42000", format!("There is no such grant defined for user '{user}' on host '{host}'")) });
                };
                if privs.iter().all(|p| p == "USAGE") {
                    continue;
                }
                if everything || revoke_all {
                    if grant {
                        auth::set_role(dir, &user, UserRole::Owner).map_err(io)?;
                    } else {
                        if urole == UserRole::Owner {
                            keeps_an_owner(dir, &user)?;
                            auth::set_role(dir, &user, UserRole::Guest).map_err(io)?;
                        }
                        auth::revoke_all(dir, &user).map_err(io)?;
                    }
                    n += 1;
                    continue;
                }
                if privs != ["SELECT"] || tdb == "*" || ttable == "*" || tdb.is_empty() {
                    return Err(unsupported(&format!("{kind} {} ON {}.{}", privs.join(", "), if tdb.is_empty() { "?" } else { &tdb }, ttable)));
                }
                if urole == UserRole::Owner {
                    // An owner reads every table already; and keeps that.
                    if !grant {
                        return Err(unsupported("REVOKE SELECT on one table from an owner (an owner has every right; REVOKE ALL PRIVILEGES makes it a guest)"));
                    }
                    continue;
                }
                if grant {
                    auth::grant(dir, &user, &tdb, &ttable).map_err(io)?;
                } else if !auth::revoke(dir, &user, &tdb, &ttable).map_err(io)? {
                    return Err((1147, "42000", format!("There is no such grant defined for user '{user}' on host '{host}' on table '{ttable}'")));
                }
                n += 1;
            }
            Ok(Some(n))
        }
    }
}

/// SHOW GRANTS [FOR u]: the rights `user` has here, as MySQL writes them.
pub(crate) fn grants_of(dir: &Path, user: &str) -> Result<Vec<String>, Err> {
    let role = exists(dir, user)?.ok_or_else(|| (1141, "42000", format!("There is no such grant defined for user '{user}' on host '%'")))?;
    let host = auth::host_of(dir, user).map_err(io)?;
    let q = |s: &str| s.replace('`', "``");
    if role == UserRole::Owner {
        return Ok(vec![format!("GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, DROP, REFERENCES, INDEX, ALTER, SHOW DATABASES, CREATE TEMPORARY TABLES, LOCK TABLES, CREATE VIEW, SHOW VIEW, TRIGGER, CREATE USER ON *.* TO `{}`@`{host}` WITH GRANT OPTION", q(user))]);
    }
    let mut out = vec![format!("GRANT USAGE ON *.* TO `{}`@`{host}`", q(user))];
    for (u, d, t) in auth::all_grants(dir).map_err(io)? {
        if u == user {
            out.push(format!("GRANT SELECT ON `{}`.`{}` TO `{}`@`{host}`", q(&d), q(&t), q(user)));
        }
    }
    Ok(out)
}

/// SHOW GRANTS FOR `user`@`host`: the account's grants, when it is that account.
pub(crate) fn grants_for(dir: &Path, user: &str, host: &str) -> Result<Vec<String>, Err> {
    let host = if host == "%" || host.is_empty() { "%" } else if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1" { "localhost" } else { host };
    if account_role(dir, user, host)?.is_none() {
        return Err((1141, "42000", format!("There is no such grant defined for user '{user}' on host '{host}'")));
    }
    grants_of(dir, user)
}

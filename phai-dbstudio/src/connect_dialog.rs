//! ConnectDialog: Add Connection. The first tab is a phai-sql file (with its password when it is
//! encrypted), the second a server; Test connection says whether it answers, and OK keeps it only
//! when the fields are filled in. The window itself is in connect_dialog_ui.rs, which Phai Studio
//! writes from connect_dialog.phf.

use crate::connect_dialog_ui::{ConnectDialogEvents, ConnectDialogUi};
use crate::source::Source;
use phai_ui::form::{close_with, DialogResult};
use phai_ui::prelude::*;

/// The tabs, in the form's order.
const FILE: usize = 0;

/// The server kinds, in `server_kind`'s order.
const KINDS: [phai_data::Kind; 2] = [phai_data::Kind::MySql, phai_data::Kind::Postgres];

#[derive(Default)]
pub struct ConnectDialog {
    /// What OK kept; read after the dialog closes (`show_dialog_for`).
    pub chosen: Option<Source>,
}

impl ConnectDialog {
    /// What the fields say, or why they are not enough.
    fn source(&self, ui: &ConnectDialogUi) -> Result<Source, String> {
        if ui.kind_tabs.selected_index() == FILE {
            let path = ui.file.text();
            if path.trim().is_empty() {
                return Err(t("Choose a file").to_string());
            }
            let password = ui.encrypted.checked().then(|| ui.key.text());
            if password.as_deref() == Some("") {
                return Err(t("An encrypted file needs its password").to_string());
            }
            return Ok(Source::File { path: path.trim().into(), password });
        }
        let host = ui.host.text();
        if host.trim().is_empty() {
            return Err(t("Type the server's host").to_string());
        }
        let kind = KINDS[ui.server_kind.selected_index().unwrap_or(0).min(KINDS.len() - 1)];
        Ok(Source::Server(phai_data::Connection {
            kind,
            host: host.trim().into(),
            port: ui.port.value().clamp(1, 65535) as u16,
            user: ui.user.text(),
            password: ui.password.text(),
            database: ui.database.text(),
            ..Default::default()
        }))
    }

    fn say(&self, ui: &ConnectDialogUi, text: &str) {
        ui.result.set_text(text);
    }
}

impl ConnectDialogEvents for ConnectDialog {
    fn loaded(&mut self, ui: &ConnectDialogUi) {
        ui.server_kind.set_selected_index(Some(0));
    }

    fn kind_changed(&mut self, ui: &ConnectDialogUi) {
        self.say(ui, "");
    }

    fn fields_changed(&mut self, ui: &ConnectDialogUi) {
        self.say(ui, "");
    }

    fn browse_clicked(&mut self, ui: &ConnectDialogUi) {
        if let Some(p) = ui.open_file("phai-sql / SQLite files|*.phdb;*.db;*.sqlite;*.sqlite3|All files|*.*") {
            ui.file.set_text(&p.to_string_lossy());
        }
    }

    fn encrypted_clicked(&mut self, ui: &ConnectDialogUi) {
        ui.key.set_enabled(ui.encrypted.checked());
    }

    /// Another kind of server: its usual port, unless one was typed.
    fn server_kind_changed(&mut self, ui: &ConnectDialogUi) {
        let usual: Vec<i32> = KINDS.iter().map(|k| k.default_port() as i32).collect();
        if usual.contains(&ui.port.value()) {
            let kind = KINDS[ui.server_kind.selected_index().unwrap_or(0).min(KINDS.len() - 1)];
            ui.port.set_value(kind.default_port() as i32);
        }
    }

    fn test_clicked(&mut self, ui: &ConnectDialogUi) {
        let answer = self.source(ui).and_then(|s| s.test());
        match answer {
            Ok(what) => self.say(ui, &tf("Connected: {0}", &[&what])),
            Err(e) => self.say(ui, &e),
        }
    }

    fn ok_clicked(&mut self, ui: &ConnectDialogUi) {
        match self.source(ui) {
            Ok(s) => {
                self.chosen = Some(s);
                close_with(ui.hwnd, DialogResult::Ok);
            }
            Err(e) => self.say(ui, &e),
        }
    }
}

//! UserDialog: a server's user account - its name and password, where it may connect from (this
//! computer only, or any computer), and its rights: every right, or reading the tables ticked.
//! OK works out the statements (accounts.rs) and leaves them in `statements` for the main window
//! to run. Editing, the name and where it connects from stay as they are (a new account for
//! that); an empty password keeps the old one. The window itself is in user_dialog_ui.rs, which
//! Phai Studio writes from user_dialog.phf.

use crate::accounts::{self, Account};
use crate::user_dialog_ui::{UserDialogEvents, UserDialogUi};
use phai_ui::form::{close_with, DialogResult};
use phai_ui::prelude::*;

#[derive(Default)]
pub struct UserDialog {
    /// The account as it is; `None` for a new one.
    pub old: Option<Account>,
    /// Every table that can be granted: database and table.
    pub all_tables: Vec<(String, String)>,
    /// What OK decided to run.
    pub statements: Vec<String>,
}

impl UserDialog {
    pub fn new(old: Option<Account>, all_tables: Vec<(String, String)>) -> UserDialog {
        UserDialog { old, all_tables, statements: Vec::new() }
    }
}

impl UserDialogEvents for UserDialog {
    fn loaded(&mut self, ui: &UserDialogUi) {
        for (d, t) in &self.all_tables {
            ui.tables.items_add(&format!("{d}.{t}"));
        }
        if let Some(o) = &self.old {
            ui.set_title(&tf("User Account {0}", &[&o.name()]));
            ui.name.set_text(&o.user);
            ui.name.set_enabled(false);
            let local = accounts::is_local(&o.host);
            ui.from_local.set_checked(local);
            ui.from_any.set_checked(!local);
            ui.from_local.set_enabled(false);
            ui.from_any.set_enabled(false);
            ui.right_all.set_checked(o.everything);
            ui.right_read.set_checked(!o.everything);
            for (i, x) in self.all_tables.iter().enumerate() {
                ui.tables.set_checked(i, o.tables.contains(x));
            }
            ui.problem.set_text(t("Leave the password empty to keep it."));
        }
        self.rights_clicked(ui);
    }

    fn rights_clicked(&mut self, ui: &UserDialogUi) {
        ui.tables.set_enabled(ui.right_read.checked());
    }

    fn ok_clicked(&mut self, ui: &UserDialogUi) {
        let user = ui.name.text().trim().to_string();
        let (password, again) = (ui.password.text(), ui.again.text());
        if user.is_empty() {
            ui.problem.set_text(t("Type the user's name"));
            return;
        }
        if password != again {
            ui.problem.set_text(t("The two passwords are not the same"));
            return;
        }
        if self.old.is_none() && password.chars().count() < crate::person_dialog::SHORTEST {
            ui.problem.set_text(&tf("A password needs at least {0} characters", &[&crate::person_dialog::SHORTEST]));
            return;
        }
        let host = match &self.old {
            Some(o) => o.host.clone(),
            None if ui.from_local.checked() => "localhost".into(),
            None => "%".into(),
        };
        let everything = ui.right_all.checked();
        let tables = if everything { Vec::new() } else { ui.tables.checked_indices().into_iter().filter_map(|i| self.all_tables.get(i).cloned()).collect() };
        let new = Account { user, host, everything, tables };
        let pw = (!password.is_empty()).then_some(password.as_str());
        self.statements = accounts::statements(self.old.as_ref(), &new, pw);
        if self.statements.is_empty() {
            ui.problem.set_text(t("No changes"));
            return;
        }
        close_with(ui.hwnd, DialogResult::Ok);
    }
}

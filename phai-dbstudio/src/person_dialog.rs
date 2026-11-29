//! PersonDialog: a person's name and password, typed twice - for key slots (set up, a person
//! added, a re-key). OK keeps them only when the name is there, the password has at least 8
//! characters and both are the same. The window itself is in person_dialog_ui.rs, which Phai
//! Studio writes from person_dialog.phf.

use crate::person_dialog_ui::{PersonDialogEvents, PersonDialogUi};
use phai_ui::form::{close_with, DialogResult};
use phai_ui::prelude::*;

/// The shortest password a slot takes.
pub const SHORTEST: usize = 8;

#[derive(Default)]
pub struct PersonDialog {
    /// What the dialog is for, above the fields.
    pub intro: String,
    /// The name it opens with; the name typed, after OK.
    pub name: String,
    pub password: String,
}

/// What is wrong with the answers, or `None`.
pub fn problem(name: &str, password: &str, again: &str) -> Option<String> {
    if name.trim().is_empty() {
        Some(t("Type the person's name").to_string())
    } else if password.chars().count() < SHORTEST {
        Some(tf("A password needs at least {0} characters", &[&SHORTEST]))
    } else if password != again {
        Some(t("The two passwords are not the same").to_string())
    } else {
        None
    }
}

impl PersonDialog {
    pub fn new(intro: &str, name: &str) -> PersonDialog {
        PersonDialog { intro: intro.to_string(), name: name.to_string(), password: String::new() }
    }
}

impl PersonDialogEvents for PersonDialog {
    fn loaded(&mut self, ui: &PersonDialogUi) {
        ui.intro.set_text(&self.intro);
        ui.person.set_text(&self.name);
    }

    fn ok_clicked(&mut self, ui: &PersonDialogUi) {
        let (name, password, again) = (ui.person.text(), ui.password.text(), ui.again.text());
        if let Some(p) = problem(&name, &password, &again) {
            ui.problem.set_text(&p);
            return;
        }
        self.name = name.trim().to_string();
        self.password = password;
        close_with(ui.hwnd, DialogResult::Ok);
    }
}

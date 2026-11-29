//! KeySlotsWindow: who can open an encrypted file - a slot for each person (their password), the
//! Windows users who open it without typing, and the recovery key - as phai-sql's key slots keep
//! them in `<file>-keys`. A plain file, or one under a single password, is put under key slots
//! here; a person is added or removed; the file is re-keyed (a new file key, after someone leaves).
//! Each new recovery key is shown once (RecoveryKeyDialog). The connection's password follows:
//! after a set-up or a re-key it is the new password typed here (`new_password`).
//! The window itself is in key_slots_window_ui.rs, which Phai Studio writes from
//! key_slots_window.phf.

use crate::key_slots_window_ui::{KeySlotsWindowEvents, KeySlotsWindowUi};
use crate::person_dialog::PersonDialog;
use crate::person_dialog_ui::PersonDialogUi;
use crate::recovery_key_dialog::RecoveryKeyDialog;
use crate::recovery_key_dialog_ui::RecoveryKeyDialogUi;
use crate::slots::{self, State};
use phai_data::Connection;
use phai_sql::SlotKind;
use phai_ui::prelude::*;

#[derive(Default)]
pub struct KeySlotsWindow {
    conn: Connection,
    /// The password the connection opens the file with from now on, when it changed here.
    pub new_password: Option<String>,
    /// The slots shown, in the list's order.
    names: Vec<String>,
}

pub fn kind_word(k: SlotKind) -> &'static str {
    match k {
        SlotKind::Password => t("Password"),
        SlotKind::Recovery => t("Recovery key"),
        SlotKind::WindowsUser => t("Windows user"),
    }
}

/// `unix` seconds as a date: 2026-11-29.
pub fn day(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

impl KeySlotsWindow {
    pub fn new(conn: Connection) -> KeySlotsWindow {
        KeySlotsWindow { conn, ..Default::default() }
    }

    fn path(&self) -> String {
        self.conn.host.clone()
    }

    fn password(&self) -> String {
        self.new_password.clone().unwrap_or_else(|| self.conn.password.clone())
    }

    /// The list and the buttons as the file is locked now.
    fn show(&mut self, ui: &KeySlotsWindowUi) {
        // The file's name, bold; where it is, in the window's title.
        let path = std::path::PathBuf::from(self.path());
        ui.file_label.set_text(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        ui.set_title(&format!("{} - {}", t("Key Slots"), path.display()));
        ui.slots.items_clear();
        self.names.clear();
        let state = slots::state(&self.path(), &self.password());
        let has_slots = matches!(state, Ok(State::Slots(_)));
        match state {
            Ok(State::Plain) => ui.state.set_text(t("Not encrypted: anyone with the file reads it. Set up key slots to encrypt it.")),
            Ok(State::Password) => ui.state.set_text(t("Encrypted with one password. Key slots give each person their own.")),
            Ok(State::Slots(list)) => {
                ui.state.set_text(&tf("Encrypted, {0} key slot(s)", &[&list.len()]));
                ui.slots.suspend_layout();
                for s in list {
                    ui.slots.items_add(&[&s.name, kind_word(s.kind), &day(s.created)]);
                    self.names.push(s.name);
                }
                ui.slots.resume_layout();
            }
            Err(e) => ui.state.set_text(&e),
        }
        ui.set_up.set_enabled(!has_slots);
        for b in [ui.add_person, ui.add_windows, ui.rekey] {
            b.set_enabled(has_slots);
        }
        self.slot_selected(ui);
    }

    /// A name and password asked for; `None` when cancelled.
    fn ask_person(ui: &KeySlotsWindowUi, intro: &str, name: &str) -> Option<(String, String)> {
        match PersonDialogUi::show_dialog_for(ui.hwnd, PersonDialog::new(intro, name)) {
            (DialogResult::Ok, Some(p)) => Some((p.name, p.password)),
            _ => None,
        }
    }

    fn show_recovery(ui: &KeySlotsWindowUi, key: String) {
        RecoveryKeyDialogUi::show_dialog(ui.hwnd, RecoveryKeyDialog { key });
    }

    /// The Windows user signed in now.
    fn windows_user() -> String {
        std::env::var("USERNAME").unwrap_or_else(|_| "Windows user".into())
    }
}

impl KeySlotsWindowEvents for KeySlotsWindow {
    fn loaded(&mut self, ui: &KeySlotsWindowUi) {
        self.show(ui);
    }

    /// Remove only for a person's slot: the recovery key stays.
    fn slot_selected(&mut self, ui: &KeySlotsWindowUi) {
        let can = ui.slots.selected_index().and_then(|i| self.names.get(i)).is_some_and(|n| n != "recovery key");
        ui.remove.set_enabled(can);
    }

    fn set_up_clicked(&mut self, ui: &KeySlotsWindowUi) {
        let Some((person, password)) = Self::ask_person(ui, t("The first person's slot: their name and password."), &Self::windows_user()) else { return };
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Key Slots"), t("Encrypting the file..."), {
            let (path, old) = (self.path(), self.password());
            let (person, password) = (person.clone(), password.clone());
            move |_| slots::set_up(&path, &old, &person, &password)
        }) {
            Some(Ok(recovery)) => {
                self.new_password = Some(password);
                Self::show_recovery(ui, recovery);
            }
            Some(Err(e)) => ui.alert(&tf("Not done: {0}", &[&e])),
            None => {}
        }
        self.show(ui);
    }

    fn add_person_clicked(&mut self, ui: &KeySlotsWindowUi) {
        let Some((person, password)) = Self::ask_person(ui, t("A new person's slot: their name and password."), "") else { return };
        if let Err(e) = slots::add_person(&self.path(), &self.password(), &person, &password) {
            ui.alert(&tf("Not done: {0}", &[&e]));
        }
        self.show(ui);
    }

    fn add_windows_clicked(&mut self, ui: &KeySlotsWindowUi) {
        let me = Self::windows_user();
        if self.names.iter().any(|n| n.eq_ignore_ascii_case(&me)) {
            ui.alert(&tf("{0} has a slot already", &[&me]));
            return;
        }
        if let Err(e) = slots::add_windows_user(&self.path(), &self.password(), &me) {
            ui.alert(&tf("Not done: {0}", &[&e]));
        }
        self.show(ui);
    }

    fn remove_clicked(&mut self, ui: &KeySlotsWindowUi) {
        let Some(name) = ui.slots.selected_index().and_then(|i| self.names.get(i)).cloned() else { return };
        if !ui.confirm(&tf("Remove {0}'s slot? Re-key the file afterwards, so a key they may have kept opens nothing.", &[&name])) {
            return;
        }
        if let Err(e) = slots::remove(&self.path(), &self.password(), &name) {
            ui.alert(&tf("Not done: {0}", &[&e]));
        } else if crate::engine::key_for(&self.path(), &self.password()).is_err() {
            // The connection's own password was that slot's.
            ui.alert(t("This connection's password opened that slot: give the connection another person's password before it is used again."));
        }
        self.show(ui);
    }

    fn rekey_clicked(&mut self, ui: &KeySlotsWindowUi) {
        if !ui.confirm(t("Re-key: the file gets a new key, and only you and a new recovery key open it - everyone else is added again afterwards. Go on?")) {
            return;
        }
        let Some((person, password)) = Self::ask_person(ui, t("Your slot under the new key: your name and a password."), &Self::windows_user()) else { return };
        match phai_ui::dialogs::wait_for(Some(ui.hwnd), t("Key Slots"), t("Re-keying the file..."), {
            let (path, old) = (self.path(), self.password());
            let (person, password) = (person.clone(), password.clone());
            move |_| slots::rekey(&path, &old, &person, &password)
        }) {
            Some(Ok(recovery)) => {
                self.new_password = Some(password);
                Self::show_recovery(ui, recovery);
            }
            Some(Err(e)) => ui.alert(&tf("Not done: {0}", &[&e])),
            None => {}
        }
        self.show(ui);
    }

    fn close_clicked(&mut self, ui: &KeySlotsWindowUi) {
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn days_from_unix_seconds() {
        assert_eq!(super::day(0), "1970-01-01");
        assert_eq!(super::day(1_795_910_400), "2026-11-29");
        assert_eq!(super::day(951_782_400), "2000-02-29");
    }
}

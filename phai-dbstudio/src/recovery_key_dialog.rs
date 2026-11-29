//! RecoveryKeyDialog: a file's new recovery key, shown this once - copied or written down - and
//! OK only after the person ticks that they have kept it. It has no close box: the key is not lost
//! by a click. The window itself is in recovery_key_dialog_ui.rs, which Phai Studio writes from
//! recovery_key_dialog.phf.

use crate::recovery_key_dialog_ui::{RecoveryKeyDialogEvents, RecoveryKeyDialogUi};
use phai_ui::form::{close_with, DialogResult};
use phai_ui::prelude::*;

#[derive(Default)]
pub struct RecoveryKeyDialog {
    pub key: String,
}

impl RecoveryKeyDialogEvents for RecoveryKeyDialog {
    fn loaded(&mut self, ui: &RecoveryKeyDialogUi) {
        ui.key_text.set_text(&self.key);
    }

    fn copy_clicked(&mut self, ui: &RecoveryKeyDialogUi) {
        set_clipboard_text(&self.key);
        ui.copy.set_text(t("Copied"));
    }

    fn kept_clicked(&mut self, ui: &RecoveryKeyDialogUi) {
        ui.ok.set_enabled(ui.kept.checked());
    }

    fn ok_clicked(&mut self, ui: &RecoveryKeyDialogUi) {
        if ui.kept.checked() {
            close_with(ui.hwnd, DialogResult::Ok);
        }
    }
}

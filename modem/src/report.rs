//! Le récit d'un réveil. Ni IMEI, ni numéro, ni identifiant de carte SIM n'y figurent.

use puces::report::{Report, hide_numbers};

const REPORT: Report = Report {
    tag: "modem",
    path: "/data/modem.txt",
    kernel: "/data/modem-noyau.txt",
};

/// Écrit une ligne. Les longs nombres sont cachés, d'où qu'ils viennent.
pub fn say(message: &str) {
    REPORT.say(&hide_numbers(message));
}

/// Recommence le récit : il ne garde que le dernier essai.
pub fn restart() {
    REPORT.restart();
}

/// Copie dans `/data` les messages du noyau sur la puce.
pub fn save_kernel_messages() {
    REPORT.save_kernel_messages(&["ccci", "modem", "md1", "ccif", "cldma", "mdee"]);
}

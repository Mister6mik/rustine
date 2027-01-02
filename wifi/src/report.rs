//! Le récit du Wi-Fi. Ni mot de passe ni clé n'y figurent, et pas non plus le nom des réseaux.

use puces::report::Report;

const REPORT: Report = Report {
    tag: "wifi",
    path: "/data/wifi.txt",
    kernel: "/data/wifi-noyau.txt",
};

/// Écrit une ligne, et s'assure qu'elle est enregistrée avant de continuer.
pub fn say(message: &str) {
    REPORT.say(message);
}

/// Recommence le rapport : il ne garde que le dernier essai.
pub fn restart() {
    REPORT.restart();
}

/// Copie dans `/data` les messages du noyau sur la radio.
pub fn save_kernel_messages() {
    REPORT.save_kernel_messages(&[
        "wmt", "wlan", "wifi", "consys", "btif", "stp", "firmware", "emi",
    ]);
}

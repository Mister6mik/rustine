//! Journal : tout passe par `/dev/kmsg`, donc visible dans `dmesg`.

use std::{fs::OpenOptions, io::Write};

/// Écrit une ligne dans le journal du noyau, ou sur stderr si c'est impossible.
pub fn log(message: &str) {
    // `<5>` = niveau NOTICE. Un seul write() par message, comme l'exige kmsg.
    let line = format!("<5>init: {message}\n");
    let written = OpenOptions::new()
        .write(true)
        .open("/dev/kmsg")
        .and_then(|mut kmsg| kmsg.write_all(line.as_bytes()));
    if written.is_err() {
        // eprintln! paniquerait si stderr était fermé.
        let _ = writeln!(std::io::stderr(), "init: {message}");
    }
}

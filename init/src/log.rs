//! Journal : tout passe par `/dev/kmsg`, donc visible dans `dmesg`.
//!
//! Les messages sont aussi gardés en mémoire, pour que `storage` les écrive dans `/data`.
//! Les y écrire ici bloquerait PID 1 si la mémoire du téléphone est en panne.

use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::Write,
    sync::{Mutex, PoisonError},
};

/// Nombre de messages gardés en attendant `/data`. Les plus anciens partent d'abord.
const CAPACITY: usize = 1000;

static PENDING: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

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

    let uptime = fs::read_to_string("/proc/uptime").unwrap_or_default();
    let uptime = uptime.split(' ').next().unwrap_or_default();
    let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
    if pending.len() >= CAPACITY {
        pending.pop_front();
    }
    pending.push_back(format!("[{uptime:>9}] {message}\n"));
}

/// Messages pas encore écrits dans `/data`. L'appelant les prend à sa charge.
pub fn take_pending() -> String {
    let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
    pending.drain(..).collect()
}

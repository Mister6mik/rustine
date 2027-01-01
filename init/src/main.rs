//! Premier programme lancé par le noyau (PID 1).
//!
//! Il monte les systèmes de fichiers virtuels, ouvre un shell sur la console
//! et un autre par USB, les relance s'ils se terminent, récupère les processus orphelins et éteint ou
//! redémarre proprement la machine.
//!
//! Règle de base : PID 1 ne doit jamais se terminer, sinon le noyau panique.
//! Chaque erreur est donc écrite dans le journal du noyau, puis on continue.

mod alive;
mod battery;
mod devices;
mod input;
mod log;
mod mounts;
mod power;
mod screen;
mod services;
mod shell;
mod storage;
mod ui;
mod usb;

use std::{convert::Infallible, process::ExitCode, thread, time::Duration};

use log::log;
use nix::{
    errno::Errno,
    sys::{
        signal::{SigSet, Signal},
        wait::{WaitPidFlag, WaitStatus, waitpid},
    },
    unistd::{Pid, alarm},
};
use power::Action;
use services::Services;
use shell::{Session, Terminal};

/// Délai avant de relancer un shell ou de réessayer l'USB.
const RETRY_SECONDS: u32 = 1;

fn main() -> ExitCode {
    if Pid::this().as_raw() != 1 {
        eprintln!("init: ce programme doit être lancé par le noyau (PID 1)");
        return ExitCode::FAILURE;
    }

    // Bloqués avant le premier fork : aucun signal ne peut se perdre.
    // `shell` rétablit un masque vide dans l'enfant.
    let signals: SigSet = [
        Signal::SIGCHLD,
        Signal::SIGALRM,
        Signal::SIGTERM,
        Signal::SIGINT,
        Signal::SIGUSR1,
        Signal::SIGUSR2,
    ]
    .into_iter()
    .collect();
    if let Err(e) = signals.thread_block() {
        log(&format!("blocage des signaux impossible : {e}"));
    }

    mounts::setup();
    log("Rustine demarre");
    storage::start();
    services::start();
    battery::start();
    ui::start();
    alive::announce();

    match supervise(&signals) {}
}

/// Boucle principale : garde les shells en vie et répond aux signaux.
///
/// Rien ici ne dort : les nouveaux essais passent par `SIGALRM`, donc un port USB
/// absent n'empêche pas de relancer la console ni d'éteindre.
fn supervise(signals: &SigSet) -> Infallible {
    let mut sessions = [Terminal::Console, Terminal::Usb].map(Session::new);
    let mut services = Services::default();
    start_missing(&mut sessions, &mut services);
    loop {
        match signals.wait() {
            Ok(Signal::SIGCHLD) => {
                // Un seul SIGCHLD peut annoncer plusieurs morts, d'où la boucle.
                while let Some(pid) = reap_one() {
                    for session in &mut sessions {
                        session.process_died(pid);
                    }
                    services.process_died(pid);
                }
                // Le délai évite de saturer le CPU si un shell meurt aussitôt lancé.
                alarm::set(RETRY_SECONDS);
            }
            Ok(Signal::SIGALRM) => start_missing(&mut sessions, &mut services),
            Ok(signal) => {
                if let Some(action) = Action::from_signal(signal) {
                    power::shutdown(action);
                    // Atteint seulement si le noyau a refusé l'arrêt. Les shells ont
                    // été tués et déjà récupérés : on repart de zéro.
                    sessions = [Terminal::Console, Terminal::Usb].map(Session::new);
                    services = Services::default();
                    start_missing(&mut sessions, &mut services);
                }
            }
            Err(e) => {
                log(&format!("attente de signal : {e}"));
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

/// Lance les shells et services manquants et programme un nouvel essai s'il en manque encore.
fn start_missing(sessions: &mut [Session], services: &mut Services) {
    let mut complete = services.update();
    for session in sessions {
        complete &= session.ensure_running();
    }
    if !complete {
        alarm::set(RETRY_SECONDS);
    }
}

/// Récupère un processus terminé, s'il y en a un.
fn reap_one() -> Option<Pid> {
    loop {
        match waitpid(None, Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::StillAlive) | Err(Errno::ECHILD) => return None,
            Ok(status) => return status.pid(),
            Err(Errno::EINTR) => {}
            Err(e) => {
                log(&format!("waitpid : {e}"));
                return None;
            }
        }
    }
}

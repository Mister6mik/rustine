//! Arrêt et redémarrage.

use std::{thread, time::Duration};

use nix::{
    errno::Errno,
    sys::{
        reboot::{RebootMode, reboot},
        signal::{Signal, kill},
        wait::{WaitPidFlag, WaitStatus, waitpid},
    },
    unistd::{Pid, sync},
};

use crate::{log::log, storage};

/// Ce qu'il faut faire de la machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Redémarrer.
    Reboot,
    /// Couper l'alimentation.
    PowerOff,
}

impl Action {
    /// Convention de `BusyBox` : `reboot` envoie SIGTERM, `poweroff` SIGUSR2 et `halt` SIGUSR1.
    ///
    /// Un téléphone « arrêté mais allumé » n'ayant pas d'intérêt, `halt` éteint aussi.
    pub fn from_signal(signal: Signal) -> Option<Self> {
        match signal {
            Signal::SIGTERM | Signal::SIGINT => Some(Self::Reboot),
            Signal::SIGUSR1 | Signal::SIGUSR2 => Some(Self::PowerOff),
            _ => None,
        }
    }
}

/// Demande l'arrêt depuis un autre thread, comme la commande `poweroff` ou `reboot`.
pub fn request(action: Action) {
    let signal = match action {
        Action::Reboot => Signal::SIGTERM,
        Action::PowerOff => Signal::SIGUSR2,
    };
    if let Err(e) = kill(Pid::this(), signal) {
        log(&format!("arret impossible : {e}"));
    }
}

/// Termine tous les processus, vide les caches disque, puis arrête la machine.
///
/// Ne revient que si le noyau refuse.
pub fn shutdown(action: Action) {
    log(&format!("arret demande : {action:?}"));
    // Les shells interactifs ignorent SIGTERM : SIGHUP leur demande de partir.
    for signal in [Signal::SIGTERM, Signal::SIGHUP, Signal::SIGCONT] {
        signal_everyone(signal);
    }
    if !wait_for_children(20) {
        signal_everyone(Signal::SIGKILL);
        wait_for_children(20);
    }
    storage::close();
    sync();

    let mode = match action {
        Action::Reboot => RebootMode::RB_AUTOBOOT,
        Action::PowerOff => RebootMode::RB_POWER_OFF,
    };
    let Err(e) = reboot(mode);
    log(&format!("le noyau refuse l'arret : {e}"));
    storage::reopen();
}

/// Envoie un signal à tous les processus sauf PID 1.
fn signal_everyone(signal: Signal) {
    match kill(Pid::from_raw(-1), signal) {
        Ok(()) | Err(Errno::ESRCH) => {}
        Err(e) => log(&format!("envoi de {signal} : {e}")),
    }
}

/// Attend la fin des enfants, au plus `tries` × 100 ms. `true` s'il n'en reste aucun.
fn wait_for_children(tries: u32) -> bool {
    for _ in 0..tries {
        loop {
            match waitpid(None, Some(WaitPidFlag::WNOHANG)) {
                Err(Errno::ECHILD) => return true,
                Ok(WaitStatus::StillAlive) | Err(_) => break,
                Ok(_) => {}
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{Action, Signal};

    #[test]
    fn follows_busybox_signals() {
        assert_eq!(Action::from_signal(Signal::SIGTERM), Some(Action::Reboot));
        assert_eq!(Action::from_signal(Signal::SIGUSR2), Some(Action::PowerOff));
        assert_eq!(Action::from_signal(Signal::SIGCHLD), None);
    }
}

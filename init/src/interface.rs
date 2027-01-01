//! L'interface tourne dans un programme à part : si elle plante, PID 1 la relance et le
//! téléphone continue.

use std::{
    fs::OpenOptions,
    io,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use nix::{
    sys::signal::SigSet,
    unistd::{Pid, setsid},
};

use crate::{log::log, services::next_delay};

const PROGRAM: &str = "/sbin/interface";

/// Le programme d'interface et son état.
#[derive(Debug)]
pub struct Interface {
    pid: Option<Pid>,
    started: Instant,
    /// Vrai jusqu'au premier lancement : l'interface montre alors le logo.
    first: bool,
    /// Attente avant le prochain lancement, doublée à chaque plantage rapide.
    delay: Duration,
}

impl Interface {
    /// Interface pas encore lancée.
    pub fn new() -> Self {
        Self {
            pid: None,
            started: Instant::now(),
            first: true,
            delay: Duration::ZERO,
        }
    }

    /// Lance l'interface si elle manque. Renvoie `true` si elle tourne au retour.
    pub fn ensure_running(&mut self) -> bool {
        if self.pid.is_none() && self.started.elapsed() >= self.delay {
            self.started = Instant::now();
            match spawn(self.first) {
                Ok(pid) => {
                    self.pid = Some(pid);
                    self.first = false;
                }
                Err(e) => {
                    log(&format!("interface : {e}"));
                    self.delay = next_delay(self.delay, Duration::ZERO);
                }
            }
        }
        self.pid.is_some()
    }

    /// Signale la mort d'un processus. L'interface sera relancée si c'était elle.
    pub fn process_died(&mut self, pid: Pid) {
        if self.pid == Some(pid) {
            self.pid = None;
            self.delay = next_delay(self.delay, self.started.elapsed());
            // Le délai compte à partir de maintenant.
            self.started = Instant::now();
            log(&format!(
                "interface terminee, relance dans {} s",
                self.delay.as_secs()
            ));
        }
    }
}

fn spawn(logo: bool) -> io::Result<Pid> {
    // Un message de plantage part dans le journal du noyau, sinon il serait perdu.
    let errors = OpenOptions::new().write(true).open("/dev/kmsg")?;
    let mut command = Command::new(PROGRAM);
    command
        .args(logo.then_some("--logo"))
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors);
    // SAFETY: entre fork et exec, seules des fonctions async-signal-safe sont permises.
    // La closure ne fait que sigprocmask(2) et setsid(2), ne capture rien, et convertir
    // un errno en io::Error n'alloue pas.
    unsafe {
        command.pre_exec(|| {
            // L'init bloque ses signaux et un enfant hérite de ce masque.
            SigSet::empty().thread_set_mask()?;
            setsid()?;
            Ok(())
        });
    }
    let child = command.spawn()?;
    // `Child` est abandonné exprès : c'est la boucle principale qui appelle waitpid.
    let pid = i32::try_from(child.id()).map_err(io::Error::other)?;
    Ok(Pid::from_raw(pid))
}

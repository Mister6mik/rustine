//! L'interface, le Wi-Fi et le réseau mobile tournent dans des programmes à part : si l'un
//! plante, PID 1 le relance et le téléphone continue.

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

/// Un programme du système et son état.
#[derive(Debug)]
pub struct Program {
    name: &'static str,
    path: &'static str,
    /// Option de tous les lancements, puis du premier seulement.
    always: Option<&'static str>,
    at_first: Option<&'static str>,
    pid: Option<Pid>,
    started: Instant,
    /// Vrai jusqu'au premier lancement.
    first: bool,
    /// Attente avant le prochain lancement, doublée à chaque plantage rapide.
    delay: Duration,
}

impl Program {
    /// Les programmes du système, pas encore lancés.
    pub fn all() -> [Self; 3] {
        // L'interface ne montre le logo qu'au démarrage, pas après un plantage.
        let interface = Self::new("interface", "/sbin/interface", None, Some("--logo"));
        [
            interface,
            Self::new("wifi", "/bin/wifi", Some("--service"), None),
            Self::new("modem", "/bin/modem", Some("--service"), None),
        ]
    }

    fn new(
        name: &'static str,
        path: &'static str,
        always: Option<&'static str>,
        at_first: Option<&'static str>,
    ) -> Self {
        Self {
            name,
            path,
            always,
            at_first,
            pid: None,
            started: Instant::now(),
            first: true,
            delay: Duration::ZERO,
        }
    }

    /// Lance le programme s'il manque. Renvoie `true` s'il tourne au retour.
    pub fn ensure_running(&mut self) -> bool {
        if self.pid.is_none() && self.started.elapsed() >= self.delay {
            self.started = Instant::now();
            let at_first = self.at_first.filter(|_| self.first);
            match spawn(self.path, self.always.into_iter().chain(at_first)) {
                Ok(pid) => {
                    self.pid = Some(pid);
                    self.first = false;
                }
                Err(e) => {
                    log(&format!("{} : {e}", self.name));
                    self.delay = next_delay(self.delay, Duration::ZERO);
                }
            }
        }
        self.pid.is_some()
    }

    /// Signale la mort d'un processus. Le programme sera relancé si c'était lui.
    pub fn process_died(&mut self, pid: Pid) {
        if self.pid == Some(pid) {
            self.pid = None;
            self.delay = next_delay(self.delay, self.started.elapsed());
            // Le délai compte à partir de maintenant.
            self.started = Instant::now();
            log(&format!(
                "{} termine, relance dans {} s",
                self.name,
                self.delay.as_secs()
            ));
        }
    }
}

fn spawn(path: &str, options: impl Iterator<Item = &'static str>) -> io::Result<Pid> {
    // Un message de plantage part dans le journal du noyau, sinon il serait perdu.
    let errors = OpenOptions::new().write(true).open("/dev/kmsg")?;
    let mut command = Command::new(path);
    command
        .args(options)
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

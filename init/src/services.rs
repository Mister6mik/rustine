//! Services : programmes de `/data/services`, lancés au démarrage et relancés s'ils s'arrêtent.
//!
//! Ajouter un fichier exécutable démarre un service, le supprimer (ou `chmod -x`) l'arrête.
//! Sa sortie va dans `/data/services-sortie/<nom>.txt`.
//!
//! PID 1 ne touche jamais à `/data` lui-même : si la mémoire du téléphone se bloquait, tout
//! s'arrêterait. Un thread lit le dossier, et un shell chargé en mémoire vive lance le programme.

use std::{
    fs, io,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use nix::{
    errno::Errno,
    sys::signal::{SigSet, Signal, kill, killpg},
    unistd::{Pid, setsid},
};

use crate::{log::log, storage};

const FOLDER: &str = "/data/services";
const SCAN_PERIOD: Duration = Duration::from_secs(2);
/// Un service qui tient moins longtemps est considéré comme en échec.
const HEALTHY: Duration = Duration::from_secs(10);
const MAX_DELAY: Duration = Duration::from_secs(60);
/// Temps laissé à un service supprimé pour s'arrêter de lui-même.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// `$0` est le nom du service. L'ancienne sortie est gardée, pour comprendre un plantage.
const LAUNCHER: &str = r#"
out=/data/services-sortie/$0
mkdir -p "${out%/*}"
[ -f "$out.txt" ] && mv -f "$out.txt" "$out-ancienne.txt"
exec "/data/services/$0" > "$out.txt" 2>&1
"#;

/// Services voulus, tels que lus dans le dossier.
static WANTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Surveille le dossier dans un thread à part, qui réveille PID 1 à chaque changement.
pub fn start() {
    let spawned = thread::Builder::new().name("services".into()).spawn(|| {
        loop {
            if storage::is_ready() {
                let found = list(Path::new(FOLDER));
                let mut wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner);
                if *wanted != found {
                    *wanted = found;
                    drop(wanted);
                    // PID 1 relance ce qui manque à chaque SIGALRM.
                    let _ = kill(Pid::this(), Signal::SIGALRM);
                }
            }
            thread::sleep(SCAN_PERIOD);
        }
    });
    if let Err(e) = spawned {
        log(&format!("services impossibles : {e}"));
    }
}

/// Noms des fichiers exécutables, triés. Les fichiers cachés sont ignorés.
fn list(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            fs::metadata(entry.path())
                .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with(['.', '-']))
        .collect();
    names.sort();
    names
}

#[derive(Debug)]
struct Service {
    name: String,
    pid: Option<Pid>,
    started: Instant,
    /// Attente avant le prochain lancement, doublée à chaque échec.
    delay: Duration,
}

/// Un service supprimé, dont des programmes tournent encore.
#[derive(Debug)]
struct Stopping {
    name: String,
    group: Pid,
    since: Instant,
}

/// Les services connus de PID 1.
#[derive(Debug, Default)]
pub struct Services {
    known: Vec<Service>,
    stopping: Vec<Stopping>,
}

impl Services {
    /// Lance et arrête ce qu'il faut. Renvoie `true` s'il ne reste rien à faire.
    pub fn update(&mut self) -> bool {
        let wanted = WANTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        self.known.retain(|service| {
            let keep = wanted.contains(&service.name);
            if !keep && let Some(pid) = service.pid {
                log(&format!("service {} arrete", service.name));
                // Le service est chef de son groupe : ses enfants partent avec lui.
                let _ = killpg(pid, Signal::SIGTERM);
                self.stopping.push(Stopping {
                    name: service.name.clone(),
                    group: pid,
                    since: Instant::now(),
                });
            }
            keep
        });
        self.forget_stopped();
        for service in &self.stopping {
            if service.since.elapsed() >= STOP_TIMEOUT {
                log(&format!("service {} force a s'arreter", service.name));
                let _ = killpg(service.group, Signal::SIGKILL);
            }
        }
        for name in wanted {
            if !self.known.iter().any(|service| service.name == name) {
                self.known.push(Service {
                    name,
                    pid: None,
                    started: Instant::now(),
                    delay: Duration::ZERO,
                });
            }
        }

        let mut complete = self.stopping.is_empty();
        for service in &mut self.known {
            // Remis aussitôt après avoir été supprimé, il attend la fin de l'ancien.
            let stopping = self.stopping.iter().any(|old| old.name == service.name);
            if service.pid.is_none() && !stopping && service.started.elapsed() >= service.delay {
                service.started = Instant::now();
                match spawn(&service.name) {
                    Ok(pid) => {
                        log(&format!("service {} lance, pid {pid}", service.name));
                        service.pid = Some(pid);
                    }
                    Err(e) => {
                        log(&format!("service {} : {e}", service.name));
                        service.delay = next_delay(service.delay, Duration::ZERO);
                    }
                }
            }
            complete &= service.pid.is_some();
        }
        complete
    }

    /// Signale la mort d'un processus. Le service sera relancé si c'était lui.
    pub fn process_died(&mut self, pid: Pid) {
        self.forget_stopped();
        for service in &mut self.known {
            if service.pid == Some(pid) {
                service.pid = None;
                let lasted = service.started.elapsed();
                service.delay = next_delay(service.delay, lasted);
                // Le délai compte à partir de maintenant.
                service.started = Instant::now();
                log(&format!(
                    "service {} termine apres {} s, relance dans {} s",
                    service.name,
                    lasted.as_secs(),
                    service.delay.as_secs()
                ));
            }
        }
    }

    /// Oublie les services supprimés dont il ne reste aucun programme.
    fn forget_stopped(&mut self) {
        self.stopping
            .retain(|service| killpg(service.group, None) != Err(Errno::ESRCH));
    }
}

/// Attente avant de relancer un programme qui a tenu `lasted`.
pub fn next_delay(previous: Duration, lasted: Duration) -> Duration {
    let shortest = Duration::from_secs(1);
    if lasted >= HEALTHY {
        shortest
    } else {
        (previous * 2).clamp(shortest, MAX_DELAY)
    }
}

fn spawn(name: &str) -> io::Result<Pid> {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", LAUNCHER, name])
        .env_clear()
        .env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin")
        .env("HOME", "/root")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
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

#[cfg(test)]
mod tests {
    use std::{env, fs, os::unix::fs::PermissionsExt, process, time::Duration};

    use super::{list, next_delay};

    #[test]
    fn lists_only_visible_executables() -> std::io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-services-{}", process::id()));
        fs::create_dir_all(folder.join("dossier"))?;
        for (name, mode) in [
            ("b", 0o755),
            ("a", 0o700),
            ("notes", 0o644),
            (".cache", 0o755),
        ] {
            fs::write(folder.join(name), "")?;
            fs::set_permissions(folder.join(name), fs::Permissions::from_mode(mode))?;
        }
        assert_eq!(list(&folder), ["a", "b"]);
        fs::remove_dir_all(&folder)?;
        assert_eq!(list(&folder), [""; 0]);
        Ok(())
    }

    #[test]
    fn failing_services_wait_longer_each_time() {
        let mut delay = Duration::ZERO;
        let mut waits = Vec::new();
        for _ in 0..8 {
            delay = next_delay(delay, Duration::from_secs(1));
            waits.push(delay.as_secs());
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(next_delay(delay, Duration::from_secs(3600)).as_secs(), 1);
    }
}

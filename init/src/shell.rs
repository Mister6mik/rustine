//! Shells interactifs, un par terminal.

use std::{
    fs::{self, OpenOptions},
    io,
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    process::{Command, Stdio},
};

use nix::{
    libc::{O_NOCTTY, STDIN_FILENO},
    sys::signal::SigSet,
    unistd::{Pid, setsid},
};

use crate::{log::log, usb};

nix::ioctl_write_int_bad!(
    /// Fait du terminal le terminal de contrôle de la session (pour Ctrl+C).
    set_controlling_tty,
    nix::libc::TIOCSCTTY
);

/// Où un shell doit tourner.
#[derive(Clone, Copy, Debug)]
pub enum Terminal {
    /// La console du noyau (port série, ou QEMU).
    Console,
    /// Le port série USB, à créer au besoin.
    Usb,
}

/// Un terminal et le shell qui l'occupe.
#[derive(Debug)]
pub struct Session {
    terminal: Terminal,
    shell: Option<Pid>,
    /// Dernière erreur écrite, pour ne pas la répéter à chaque nouvel essai.
    last_error: Option<String>,
}

impl Session {
    /// Session sans shell pour l'instant.
    pub const fn new(terminal: Terminal) -> Self {
        Self {
            terminal,
            shell: None,
            last_error: None,
        }
    }

    /// Lance un shell s'il en manque un. Renvoie `true` si la session en a un au retour.
    pub fn ensure_running(&mut self) -> bool {
        if self.shell.is_some() {
            return true;
        }
        match self.terminal.open_name().and_then(|tty| spawn(&tty)) {
            Ok(pid) => {
                self.shell = Some(pid);
                self.last_error = None;
                true
            }
            Err(e) => {
                let message = format!("pas encore de shell sur {:?} : {e}", self.terminal);
                if self.last_error.as_ref() != Some(&message) {
                    log(&message);
                    self.last_error = Some(message);
                }
                false
            }
        }
    }

    /// Signale la mort d'un processus. Le shell est oublié si c'était lui.
    pub fn process_died(&mut self, pid: Pid) {
        if self.shell == Some(pid) {
            self.shell = None;
            log(&format!("shell termine sur {:?}, relance", self.terminal));
        }
    }
}

impl Terminal {
    /// Prépare le terminal et renvoie son nom dans `/dev`.
    fn open_name(self) -> io::Result<String> {
        match self {
            Self::Console => {
                // /dev/console ne peut pas être un terminal de contrôle : on prend
                // le vrai terminal qui se cache derrière.
                let active = fs::read_to_string("/sys/class/tty/console/active")?;
                active_console(&active)
                    .map(str::to_owned)
                    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "aucune console active"))
            }
            Self::Usb => usb::setup().map(|()| usb::TTY.to_owned()),
        }
    }
}

/// Lance `/bin/sh` sur `/dev/<name>` et renvoie son PID.
fn spawn(name: &str) -> io::Result<Pid> {
    let tty = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOCTTY)
        .open(format!("/dev/{name}"))?;

    let mut command = Command::new("/bin/sh");
    command
        .arg0("-sh")
        .env_clear()
        .env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin")
        .env("HOME", "/root")
        .env("TERM", "linux")
        .current_dir("/")
        .stdin(Stdio::from(tty.try_clone()?))
        .stdout(Stdio::from(tty.try_clone()?))
        .stderr(Stdio::from(tty));
    // SAFETY: entre fork et exec, seules des fonctions async-signal-safe sont
    // permises. La closure ne fait que sigprocmask(2), setsid(2) et ioctl(2), et
    // convertir un errno en io::Error n'alloue pas. Elle ne capture rien, et le
    // descripteur 0 est le terminal, que `Command` installe avant de l'appeler.
    unsafe {
        command.pre_exec(|| {
            // L'init bloque ses signaux et un enfant hérite de ce masque : sans
            // cette ligne, Ctrl+C serait sans effet dans tout le système.
            SigSet::empty().thread_set_mask()?;
            setsid()?;
            set_controlling_tty(STDIN_FILENO, 0)?;
            Ok(())
        });
    }
    let child = command.spawn()?;
    // `Child` est abandonné exprès : c'est la boucle principale qui appelle waitpid.
    let pid = i32::try_from(child.id()).map_err(io::Error::other)?;
    log(&format!("shell lance sur {name}, pid {pid}"));
    Ok(Pid::from_raw(pid))
}

/// La dernière console listée est celle que le noyau relie à `/dev/console`.
fn active_console(active: &str) -> Option<&str> {
    active.split_ascii_whitespace().next_back()
}

#[cfg(test)]
mod tests {
    use super::active_console;

    #[test]
    fn picks_last_console() {
        assert_eq!(active_console("tty0 ttyAMA0\n"), Some("ttyAMA0"));
        assert_eq!(active_console("\n"), None);
    }
}

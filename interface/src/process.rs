//! Lancer un programme : sans aucun droit, ou dans un pseudo-terminal.

use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, Stdio},
};

use commun::{contacts, messages};
use nix::{
    fcntl::{FcntlArg, FdFlag, OFlag, fcntl},
    libc::STDIN_FILENO,
    pty::{Winsize, openpty},
    sys::{
        prctl::{set_no_new_privs, set_pdeathsig},
        signal::Signal,
    },
    unistd::{Gid, Uid, getppid, setgid, setgroups, setsid, setuid, tcgetpgrp},
};

use crate::{
    access::{INTERNET_GROUP, Rights, cut_network, is_enforced},
    files,
    log::log,
};

nix::ioctl_write_int_bad!(
    /// Fait du terminal le terminal de contrôle de la session (pour Ctrl+C).
    set_controlling_tty,
    nix::libc::TIOCSCTTY
);

nix::ioctl_write_ptr_bad!(
    /// Donne au terminal sa nouvelle taille. Le noyau prévient le programme.
    set_window_size,
    nix::libc::TIOCSWINSZ,
    Winsize
);

/// Ce programme tournera sous l'utilisateur `user`, sans aucun droit, et s'arrêtera avec
/// l'interface. Le noyau lui refuse ce que `rights` ne donne pas.
pub fn confine(command: &mut Command, user: u32, rights: Rights) {
    let parent = std::process::id();
    let (user, group) = (Uid::from_raw(user), Gid::from_raw(user));
    let given = rights.given();
    let groups: Vec<_> = [
        (given.internet, INTERNET_GROUP),
        (given.reads, files::READERS),
        (given.writes, files::WRITERS),
        (given.messages, messages::GROUP),
        (given.messages, contacts::GROUP),
    ]
    .into_iter()
    .filter_map(|(given, group)| given.then_some(Gid::from_raw(group)))
    .collect();
    let filtered = !given.internet && is_enforced();
    // SAFETY: entre fork et exec, seules des fonctions async-signal-safe sont
    // permises. La closure ne fait que des appels système directs, et n'alloue pas :
    // convertir un errno ou un `ErrorKind` en io::Error ne réserve pas de mémoire.
    unsafe {
        command.pre_exec(move || {
            // Les groupes et l'utilisateur d'abord : après, l'appli n'en a plus le droit.
            setgroups(&groups)?;
            setgid(group)?;
            setuid(user)?;
            set_no_new_privs()?;
            // Un programme bloqué ne doit pas survivre à l'interface.
            set_pdeathsig(Signal::SIGKILL)?;
            // L'interface a pu mourir juste avant cet appel.
            if getppid().as_raw().cast_unsigned() != parent {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if filtered {
                cut_network()?;
            }
            Ok(())
        });
    }
}

/// Ce programme gardera ce descripteur, sous le même numéro.
pub fn hand_over(command: &mut Command, descriptor: OwnedFd) {
    // SAFETY: entre fork et exec, la closure ne fait que fcntl(2), qui est async-signal-safe,
    // et convertir un errno en io::Error n'alloue pas. Elle possède le descripteur : il est
    // encore ouvert à ce moment.
    unsafe {
        command.pre_exec(move || {
            fcntl(&descriptor, FcntlArg::F_SETFD(FdFlag::empty()))?;
            Ok(())
        });
    }
}

/// Un programme lancé, et notre côté de son terminal.
#[derive(Debug)]
pub struct Process {
    child: Child,
    terminal: File,
}

impl Process {
    /// Lance `/bin/sh` avec ces arguments dans un terminal de cette taille.
    pub fn shell(arguments: &[&str], rows: usize, columns: usize) -> io::Result<Self> {
        let window = window(rows, columns)?;
        let pty = openpty(&window, None)?;
        // Sans CLOEXEC, le programme garderait notre côté ouvert et ne verrait jamais
        // l'interface disparaître. Lire et écrire ne doivent jamais bloquer l'interface.
        fcntl(&pty.master, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
        fcntl(&pty.master, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
        let slave = File::from(pty.slave);

        let mut command = Command::new("/bin/sh");
        command
            .args(arguments)
            .env_clear()
            .env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin")
            .env("HOME", "/root")
            .env("TERM", "linux")
            .current_dir("/")
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        // SAFETY: entre fork et exec, seules des fonctions async-signal-safe sont
        // permises. La closure ne fait que setsid(2) et ioctl(2), et convertir un errno en
        // io::Error n'alloue pas. Elle ne capture rien, et le descripteur 0 est le
        // terminal, que `Command` installe avant de l'appeler.
        unsafe {
            command.pre_exec(|| {
                setsid()?;
                set_controlling_tty(STDIN_FILENO, 0)?;
                Ok(())
            });
        }
        let child = command.spawn()?;
        Ok(Self {
            child,
            terminal: File::from(pty.master),
        })
    }

    /// Change la taille du terminal.
    pub fn resize(&self, rows: usize, columns: usize) -> io::Result<()> {
        let window = window(rows, columns)?;
        // SAFETY: `TIOCSWINSZ` lit un `winsize` à cette adresse. `window` en est un, entier, et
        // il vit jusqu'au retour de l'appel. Le descripteur est ouvert, car `self` le possède.
        unsafe { set_window_size(self.terminal.as_raw_fd(), &raw const window) }?;
        Ok(())
    }

    /// Vrai si une commande est au premier plan, à la place du shell.
    pub fn is_busy(&self) -> bool {
        // Le shell est chef de sa session : son groupe porte son numéro.
        tcgetpgrp(&self.terminal)
            .is_ok_and(|group| group.as_raw().cast_unsigned() != self.child.id())
    }

    pub fn descriptor(&self) -> BorrowedFd<'_> {
        self.terminal.as_fd()
    }

    /// Lit la sortie disponible. `Ok(None)` s'il n'y a rien, une erreur si c'est fini.
    pub fn read(&mut self, buffer: &mut [u8]) -> io::Result<Option<usize>> {
        loop {
            return match self.terminal.read(buffer) {
                Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(length) => Ok(Some(length)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
        }
    }

    /// Envoie des touches. Elles sont perdues si le programme ne lit plus rien.
    pub fn write(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Err(e) = self.terminal.write_all(bytes) {
            log(&format!("touches perdues : {e}"));
        }
    }
}

fn window(rows: usize, columns: usize) -> io::Result<Winsize> {
    let size = |n: usize| u16::try_from(n).map_err(io::Error::other);
    Ok(Winsize {
        ws_row: size(rows)?,
        ws_col: size(columns)?,
        ws_xpixel: 0,
        ws_ypixel: 0,
    })
}

impl Drop for Process {
    fn drop(&mut self) {
        // Fermer le terminal envoie ensuite SIGHUP aux programmes encore au premier plan.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

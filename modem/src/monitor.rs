//! Démarre et surveille la puce, par le pilote `ccci` du noyau.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::fd::AsRawFd,
    thread,
};

use crate::{report::say, wire::word};

/// Nombre de mots des réglages de démarrage.
const SETTINGS: usize = 16;

mod ioctl {
    use nix::{request_code_none, request_code_read, request_code_write};

    use super::SETTINGS;

    nix::ioctl_read_bad!(state, request_code_read!(b'C', 1, size_of::<u32>()), u32);
    // Le pilote numérote cette commande comme si elle ne prenait rien.
    nix::ioctl_write_ptr_bad!(stop, request_code_none!(b'C', 12), u32);
    nix::ioctl_none_bad!(start, request_code_none!(b'C', 13));
    nix::ioctl_write_ptr_bad!(
        settings,
        request_code_write!(b'C', 47, size_of::<[u32; SETTINGS]>()),
        [u32; SETTINGS]
    );

    #[cfg(test)]
    mod tests {
        use nix::{request_code_none, request_code_read, request_code_write};

        #[test]
        fn commands_have_the_driver_numbers() {
            let code = request_code_write!(b'C', 47, size_of::<[u32; 16]>());
            assert_eq!(code & 0xffff_ffff, 0x4040_432f);
            assert_eq!(request_code_read!(b'C', 1, 4) & 0xffff_ffff, 0x8004_4301);
            assert_eq!(request_code_none!(b'C', 12) & 0xffff_ffff, 0x430c);
        }
    }
}

/// Où en est la puce, selon le noyau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Off,
    Starting,
    Ready,
    Crashed,
}

/// La commande de la puce. Le noyau l'endort quand ce fichier est fermé.
#[derive(Debug)]
pub struct Monitor(File);

impl Monitor {
    pub fn open(path: &std::path::Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self(file))
    }

    /// Lance la puce. Ses fichiers doivent déjà être servis.
    pub fn start(&self) -> io::Result<()> {
        let mut settings = [0; SETTINGS];
        // Ne rien changer à ce que la puce raconte quand elle plante.
        if let Some(traces) = settings.get_mut(2) {
            *traces = u32::MAX;
        }
        // SAFETY: le noyau lit seize mots de 32 bits à cette adresse.
        let set = unsafe { ioctl::settings(self.0.as_raw_fd(), &raw const settings) };
        if let Err(e) = set {
            say(&format!("réglages de démarrage refusés : {e}"));
        }
        // SAFETY: cette commande n'a pas de paramètre.
        unsafe { ioctl::start(self.0.as_raw_fd()) }?;
        Ok(())
    }

    /// Endort la puce.
    pub fn stop(&self) -> io::Result<()> {
        let kind = 0;
        // SAFETY: le noyau lit un mot de 32 bits à cette adresse.
        unsafe { ioctl::stop(self.0.as_raw_fd(), &raw const kind) }?;
        Ok(())
    }

    pub fn stage(&self) -> io::Result<Stage> {
        let mut state = 0;
        // SAFETY: le noyau écrit un mot de 32 bits à cette adresse.
        unsafe { ioctl::state(self.0.as_raw_fd(), &raw mut state) }?;
        Ok(match state {
            1 => Stage::Starting,
            2 => Stage::Ready,
            3 => Stage::Crashed,
            _ => Stage::Off,
        })
    }

    /// Raconte ce que le noyau annonce, jusqu'à la fin du programme.
    pub fn listen(&self) -> io::Result<()> {
        let mut file = self.0.try_clone()?;
        thread::spawn(move || {
            let mut message = [0; 64];
            while let Ok(length) = file.read(&mut message) {
                if length < 16 {
                    return;
                }
                let number = word(&message, 4).unwrap_or_default();
                say(&format!("annonce du noyau : {}", name_of(number)));
            }
        });
        Ok(())
    }
}

fn name_of(number: u32) -> &'static str {
    match number.wrapping_sub(0xfaf5_0000) {
        1 => "arrêt forcé",
        2 => "arrêt pour le mode avion",
        3 => "démarrage forcé",
        4 => "démarrage après le mode avion",
        5 => "redémarrage demandé",
        6 => "la puce a planté",
        7 => "demande l'état de la batterie",
        8 => "type de réglages à garder",
        9 => "réglages changés",
        10 => "tirage au hasard",
        _ => "inconnue",
    }
}

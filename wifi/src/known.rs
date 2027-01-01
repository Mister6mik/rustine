//! Ce que le Wi-Fi garde dans `/data/wifi` entre deux démarrages.
//!
//! Le mot de passe lui-même n'est pas gardé, seulement la clé qu'on en tire. Elle ouvre quand
//! même ce réseau : le dossier n'est lisible que par root.

use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use commun::wifi::{Name, hex, unhex};

use crate::wpa::Master;

/// Ce qu'il faut pour entrer sur un réseau.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Rien : il est ouvert.
    Free,
    /// La clé tirée du mot de passe.
    Key(Master),
}

/// Les réseaux connus et les réglages.
pub struct Memory {
    folder: PathBuf,
    networks: Vec<(Name, Access)>,
}

impl Memory {
    pub fn open(folder: &Path) -> Self {
        let text = fs::read_to_string(folder.join("reseaux")).unwrap_or_default();
        let parse = |line: &str| {
            let (name, key) = line.split_once('\t')?;
            let key = match key {
                "" => Access::Free,
                key => Access::Key(unhex(key)?.try_into().ok()?),
            };
            Some((Name(unhex(name)?), key))
        };
        Self {
            folder: folder.to_owned(),
            networks: text.lines().filter_map(parse).collect(),
        }
    }

    pub fn find(&self, name: &Name) -> Option<Access> {
        let mut networks = self.networks.iter();
        networks.find_map(|(known, key)| (known == name).then_some(*key))
    }

    pub fn is_empty(&self) -> bool {
        self.networks.is_empty()
    }

    pub fn remember(&mut self, name: &Name, access: Access) -> io::Result<()> {
        if self.find(name) == Some(access) {
            return Ok(());
        }
        self.networks.retain(|(known, _)| known != name);
        self.networks.push((name.clone(), access));
        self.save()
    }

    pub fn forget(&mut self, name: &Name) -> io::Result<()> {
        self.networks.retain(|(known, _)| known != name);
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let mut text = String::new();
        for (name, access) in &self.networks {
            let key = match access {
                Access::Free => String::new(),
                Access::Key(key) => hex(key),
            };
            text.extend([&hex(&name.0), "\t", &key, "\n"]);
        }
        self.write("reseaux", &text)
    }

    /// Vrai si une marque a été posée.
    pub fn has(&self, mark: Mark) -> bool {
        self.folder.join(mark.file()).exists()
    }

    /// Pose ou retire une marque, et s'assure qu'elle est enregistrée.
    pub fn set(&self, mark: Mark, on: bool) -> io::Result<()> {
        if on {
            return self.write(mark.file(), "");
        }
        match fs::remove_file(self.folder.join(mark.file())) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => self.sync(),
        }
    }

    /// Remplace un fichier d'un coup : une coupure laisse l'ancien ou le nouveau.
    fn write(&self, name: &str, text: &str) -> io::Result<()> {
        let mut builder = DirBuilder::new();
        builder.recursive(true).mode(0o700).create(&self.folder)?;
        let temporary = self.folder.join("nouveau");
        let _ = fs::remove_file(&temporary);
        let mut options = OpenOptions::new();
        let mut file = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, self.folder.join(name))?;
        self.sync()
    }

    fn sync(&self) -> io::Result<()> {
        match File::open(&self.folder) {
            Ok(folder) => folder.sync_all(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// Une information qui tient dans la présence d'un fichier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Le Wi-Fi doit s'allumer au démarrage.
    On,
    /// La radio vient d'être allumée. Encore là au démarrage suivant, cette marque veut dire
    /// que le téléphone s'est sans doute planté.
    Trying,
}

impl Mark {
    fn file(self) -> &'static str {
        match self {
            Self::On => "allume",
            Self::Trying => "essai",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::fs::PermissionsExt, process};

    use super::*;

    #[test]
    fn remembers_networks_and_marks() -> io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-wifi-{}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        let (home, cafe) = (Name(b"maison\t1".to_vec()), Name(b"caf\xe9".to_vec()));
        let mut memory = Memory::open(&folder);
        assert!(memory.is_empty() && !memory.has(Mark::On));
        memory.remember(&home, Access::Key([1; 32]))?;
        memory.remember(&cafe, Access::Free)?;
        memory.remember(&home, Access::Key([2; 32]))?;
        memory.set(Mark::On, true)?;
        let mut again = Memory::open(&folder);
        assert!(again.find(&home) == Some(Access::Key([2; 32])));
        assert!(again.find(&cafe) == Some(Access::Free));
        assert!(again.has(Mark::On) && !again.has(Mark::Trying));
        let mode = fs::metadata(folder.join("reseaux"))?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "lisible par root seulement");
        again.forget(&home)?;
        again.set(Mark::On, false)?;
        again.set(Mark::On, false)?;
        let last = Memory::open(&folder);
        assert!(last.find(&home).is_none());
        assert!(!last.has(Mark::On));
        fs::remove_dir_all(&folder)
    }
}

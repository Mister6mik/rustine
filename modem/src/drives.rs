//! Les « lecteurs » de la puce : `Z:\NVRAM\…` désigne un dossier du téléphone.
//!
//! Les partitions d'usine ne sont jamais modifiées. La puce lit et écrit dans une copie, gardée
//! dans `/data` et lisible par root seulement : elle contient ce qui identifie le téléphone.

use std::{
    fs::{self, DirBuilder, File, FileTimes, OpenOptions, Permissions},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use crate::failure::Failure;

/// Un dossier d'usine trop gros ou trop profond n'en est pas un.
const COPY_MAX: u64 = 96 << 20;
const DEPTH_MAX: u32 = 12;

/// Un lecteur.
#[derive(Clone, Debug)]
pub struct Drive {
    pub letter: char,
    pub root: PathBuf,
    /// Vrai pour une copie : les fichiers du fabricant ne se modifient pas.
    pub writable: bool,
}

/// Un chemin de la puce, retrouvé sur le téléphone.
#[derive(Debug)]
pub struct Place {
    pub path: PathBuf,
    pub drive: Drive,
}

impl Place {
    /// Refuse de toucher aux fichiers du fabricant.
    pub fn into_writable(self) -> Result<Self, Failure> {
        if self.drive.writable && self.path != self.drive.root {
            Ok(self)
        } else {
            Err(Failure::Denied)
        }
    }
}

/// Relit un texte de la puce : des mots de 16 bits, jusqu'au premier zéro.
pub fn text(data: &[u8]) -> Result<String, Failure> {
    let (pairs, _) = data.as_chunks();
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    if units.len() > 512 {
        return Err(Failure::TooLong);
    }
    String::from_utf16(&units).map_err(|_| Failure::BadName)
}

/// Retrouve un fichier. Son dernier dossier peut manquer : la puce va peut-être le créer.
///
/// Comme sous FAT, les majuscules ne comptent pas.
pub fn find(drives: &[Drive], name: &str) -> Result<Place, Failure> {
    let (letter, rest) = name.split_once(':').ok_or(Failure::BadName)?;
    let drive = drives
        .iter()
        .find(|drive| letter.eq_ignore_ascii_case(drive.letter.encode_utf8(&mut [0; 4])))
        .ok_or(Failure::Denied)?;
    let mut path = drive.root.clone();
    for part in rest.split(['\\', '/']) {
        match part {
            "" | "." => continue,
            ".." => return Err(Failure::BadName),
            _ => {}
        }
        let exact = path.join(part);
        path = match fs::symlink_metadata(&exact) {
            Ok(_) => exact,
            Err(_) => alike(&path, part).unwrap_or(exact),
        };
        // Un lien pourrait mener hors du lecteur.
        if path.is_symlink() {
            return Err(Failure::Denied);
        }
    }
    Ok(Place {
        path,
        drive: drive.clone(),
    })
}

/// Le fichier de ce dossier dont le nom ne diffère que par les majuscules.
fn alike(folder: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let found = entry.file_name();
        found
            .to_str()?
            .eq_ignore_ascii_case(name)
            .then(|| entry.path())
    })
}

/// Crée un dossier que seul root peut lire.
pub fn private_folder(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    fs::set_permissions(path, Permissions::from_mode(0o700))
}

/// Copie un dossier d'usine, une seule fois : la puce y garde ensuite ses propres réglages.
///
/// Une copie interrompue recommence : elle ne prend son nom qu'une fois finie.
pub fn copy_once(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Ok(());
    }
    let temporary = to.with_extension("en-cours");
    if temporary.exists() {
        fs::remove_dir_all(&temporary)?;
    }
    private_folder(&temporary)?;
    copy(from, &temporary, 0, &mut 0)?;
    nix::unistd::sync();
    fs::rename(&temporary, to)
}

fn copy(from: &Path, to: &Path, depth: u32, total: &mut u64) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            if depth >= DEPTH_MAX {
                return Err(io::Error::other("dossier trop profond"));
            }
            private_folder(&target)?;
            copy(&entry.path(), &target, depth + 1, total)?;
        } else if kind.is_file() {
            let mut source = File::open(entry.path())?;
            let info = source.metadata()?;
            *total = total.saturating_add(info.len());
            if *total > COPY_MAX {
                return Err(io::Error::other("dossier trop gros"));
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(target)?;
            io::copy(&mut source, &mut file)?;
            file.set_times(FileTimes::new().set_modified(info.modified()?))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::{Folder, utf16};

    fn drives(folder: &Folder) -> Vec<Drive> {
        let drive = |letter, name: &str, writable| Drive {
            letter,
            root: folder.0.join(name),
            writable,
        };
        vec![drive('Z', "copie", true), drive('W', "fabricant", false)]
    }

    #[test]
    fn a_path_ignores_case_and_stays_in_its_drive() -> io::Result<()> {
        let folder = Folder::new("chemins")?;
        fs::create_dir_all(folder.0.join("copie/NVRAM"))?;
        std::os::unix::fs::symlink("/etc", folder.0.join("copie/dehors"))?;
        let drives = drives(&folder);
        let path = |name| find(&drives, name).map(|place| place.path);
        let root = folder.0.join("copie");
        assert_eq!(path(r"Z:\nvram\NEUF"), Ok(root.join("NVRAM/NEUF")));
        assert_eq!(path(r"z:\NVRAM\\."), Ok(root.join("NVRAM")));
        assert_eq!(path(r"Z:\NVRAM\..\..\x"), Err(Failure::BadName));
        assert_eq!(path(r"Z:\dehors\passwd"), Err(Failure::Denied));
        assert_eq!(path(r"C:\x"), Err(Failure::Denied));
        assert_eq!(path(r"é:\x"), Err(Failure::Denied));
        assert_eq!(path("x"), Err(Failure::BadName));
        let write = |name| find(&drives, name).and_then(Place::into_writable).err();
        assert_eq!(write(r"Z:\x"), None);
        assert_eq!(write(r"Z:\"), Some(Failure::Denied));
        assert_eq!(write(r"W:\x"), Some(Failure::Denied));
        Ok(())
    }

    #[test]
    fn a_factory_folder_is_copied_once_and_privately() -> io::Result<()> {
        let folder = Folder::new("usine")?;
        let (from, to) = (folder.0.join("usine"), folder.0.join("copie"));
        fs::create_dir_all(from.join("a/b"))?;
        fs::write(from.join("a/b/reglage"), "1")?;
        // Une copie interrompue.
        fs::create_dir_all(folder.0.join("copie.en-cours/vieux"))?;
        copy_once(&from, &to)?;
        assert!(!to.join("vieux").exists());
        let mode = |path: &Path| fs::metadata(path).map(|info| info.permissions().mode() & 0o777);
        assert_eq!(mode(&to.join("a/b/reglage"))?, 0o600);
        assert_eq!(mode(&to.join("a"))?, 0o700);
        // Ce que la puce a changé reste.
        fs::write(to.join("a/b/reglage"), "2")?;
        copy_once(&from, &to)?;
        assert_eq!(fs::read(to.join("a/b/reglage"))?, b"2");
        assert_eq!(fs::read(from.join("a/b/reglage"))?, b"1");
        Ok(())
    }

    #[test]
    fn reads_a_name() {
        assert_eq!(text(&utf16("Z:\\A")), Ok("Z:\\A".to_owned()));
        assert_eq!(text(&[0xd8; 3]), Err(Failure::BadName));
        assert_eq!(text(&[65, 0].repeat(600)), Err(Failure::TooLong));
    }
}

//! Le dossier des fichiers reçus : leurs noms, leur place, et un envoi en cours.

use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use nix::{libc::O_NOFOLLOW, sys::statvfs::statvfs};

/// Place laissée libre pour le reste du téléphone.
const MARGIN: u64 = 200_000_000;
/// Un nom de fichier fait 255 octets au plus, et il faut pouvoir y ajouter un numéro.
const LONGEST: usize = 200;
/// Début du nom d'un envoi en cours. Un fichier caché n'est ni montré, ni partagé.
const PARTIAL: &str = ".envoi-";

/// Un fichier reçu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub size: u64,
    /// Quand il est arrivé, en secondes depuis 1970.
    pub at: i64,
}

#[derive(Clone, Debug)]
pub struct Shelf(PathBuf);

/// Le nom sous lequel garder un fichier venu d'ailleurs.
pub fn tidy(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        // Ceux-là écrivent à l'envers, et font passer une extension pour une autre.
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}'))
        .filter(|c| !c.is_control())
        .collect();
    let clean = clean.trim().trim_start_matches('.').trim();
    if clean.is_empty() {
        return "fichier".to_owned();
    }
    let (stem, extension) = split(clean);
    let room = LONGEST.saturating_sub(extension.len());
    format!(
        "{}{extension}",
        stem.get(..stem.floor_char_boundary(room))
            .unwrap_or_default()
    )
}

/// Sépare un nom et son extension, point compris.
fn split(name: &str) -> (&str, &str) {
    let dot = name
        .rfind('.')
        .filter(|dot| *dot > 0 && name.len() - dot <= 12);
    name.split_at(dot.unwrap_or(name.len()))
}

impl Shelf {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self(folder.into())
    }

    /// Les fichiers, du plus récent au plus ancien.
    pub fn all(&self) -> Vec<Item> {
        let Ok(entries) = fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let mut items: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                // Sans suivre les liens : seul un vrai fichier est montré.
                let info = entry.metadata().ok()?;
                let at = info.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
                (info.is_file() && !name.starts_with('.')).then(|| Item {
                    name,
                    size: info.len(),
                    at: i64::try_from(at.as_secs()).unwrap_or(0),
                })
            })
            .collect();
        items.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.name.cmp(&b.name)));
        items
    }

    /// Octets qu'on peut encore recevoir.
    #[allow(
        clippy::useless_conversion,
        reason = "ces nombres sont plus courts sur le téléphone"
    )]
    pub fn room(&self) -> u64 {
        let free = statvfs(&self.0).map_or(0, |info| {
            u64::from(info.blocks_available()).saturating_mul(u64::from(info.fragment_size()))
        });
        free.saturating_sub(MARGIN)
    }

    /// Chemin d'un fichier de ce dossier. `None` si ce nom mène ailleurs.
    fn path(&self, name: &str) -> Option<PathBuf> {
        let plain = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\0']);
        plain.then(|| self.0.join(name))
    }

    /// Ouvre un fichier pour l'envoyer, avec sa taille.
    pub fn open(&self, name: &str) -> io::Result<(File, u64)> {
        let path = self.path(name).ok_or(io::ErrorKind::NotFound)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW)
            .open(path)?;
        let info = file.metadata()?;
        if !info.is_file() {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok((file, info.len()))
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path(name).ok_or(io::ErrorKind::NotFound)?)
    }

    /// Jette ce qui reste d'envois coupés.
    pub fn sweep(&self) {
        for entry in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(PARTIAL) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Reçoit un fichier de `length` octets, et renvoie son nom. `going` est appelé après chaque
    /// morceau, et répond faux pour tout arrêter : rien n'est alors gardé.
    pub fn receive(
        &self,
        name: &str,
        length: u64,
        from: &mut impl Read,
        mut going: impl FnMut(u64) -> bool,
    ) -> io::Result<String> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let number = now.unwrap_or_default().as_nanos();
        let partial = self.0.join(format!("{PARTIAL}{number}"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            // Les autres applis ne le lisent qu'une fois entier.
            .mode(0o600)
            .open(&partial)?;
        let received = copy(from, &mut file, length, &mut going);
        let kept = received.and_then(|()| {
            // Lisible par les applis qui ont passé la porte du dossier.
            file.set_permissions(Permissions::from_mode(0o644))?;
            self.keep(&partial, &tidy(name))
        });
        if kept.is_err() {
            let _ = fs::remove_file(&partial);
        }
        kept
    }

    /// Donne son nom à un envoi fini, sans rien écraser.
    fn keep(&self, partial: &Path, name: &str) -> io::Result<String> {
        let (stem, extension) = split(name);
        for number in 1..1000 {
            let wanted = if number == 1 {
                name.to_owned()
            } else {
                format!("{stem} ({number}){extension}")
            };
            // Un lien échoue si le nom est pris, alors qu'un changement de nom écraserait.
            match fs::hard_link(partial, self.0.join(&wanted)) {
                Ok(()) => {
                    fs::remove_file(partial)?;
                    return Ok(wanted);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    length: u64,
    going: &mut impl FnMut(u64) -> bool,
) -> io::Result<()> {
    let mut piece = vec![0; 64 << 10];
    let mut left = length;
    while left > 0 {
        let most = usize::try_from(left).map_or(piece.len(), |left| left.min(piece.len()));
        let space = piece.get_mut(..most).unwrap_or_default();
        let read = match from.read(space) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(space.get(..read).unwrap_or_default())?;
        left -= read as u64;
        if !going(length - left) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::fs::symlink, process};

    use super::*;

    #[test]
    fn names_cannot_lead_elsewhere() {
        for (name, kept) in [
            ("Quai 7.mp3", "Quai 7.mp3"),
            ("../../etc/passwd", "passwd"),
            ("C:\\Musique\\été.mp3", "été.mp3"),
            ("..", "fichier"),
            (".cache", "cache"),
            ("a\0b\nc", "abc"),
            ("photo\u{202e}3pm.exe", "photo3pm.exe"),
            ("  ", "fichier"),
        ] {
            assert_eq!(tidy(name), kept);
        }
        let long = tidy(&format!("{}.epub", "é".repeat(300)));
        assert!(long.len() <= LONGEST && long.ends_with("é.epub"), "{long}");
    }

    #[test]
    fn files_are_received_whole_or_not_at_all() -> io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-depot-{}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder)?;
        let shelf = Shelf::new(&folder);
        let send = |name: &str, text: &str, length| {
            shelf.receive(name, length, &mut text.as_bytes(), |_| true)
        };
        assert_eq!(send("a.txt", "bonjour, et la suite", 7)?, "a.txt");
        assert_eq!(send("x/a.txt", "salut", 5)?, "a (2).txt");
        assert_eq!(send("vide", "", 0)?, "vide");
        assert!(send("coupe", "bon", 7).is_err());
        let stopped = shelf.receive("b", 7, &mut "bonjour".as_bytes(), |_| false);
        assert!(stopped.is_err());
        assert_eq!(fs::read(folder.join("a.txt"))?, b"bonjour");
        assert_eq!(fs::read_dir(&folder)?.count(), 3, "rien ne traîne");

        symlink("/etc/passwd", folder.join("lien"))?;
        assert!(shelf.open("lien").is_err());
        assert!(shelf.open("../a.txt").is_err());
        assert!(!shelf.all().iter().any(|item| item.name == "lien"));
        assert_eq!(shelf.open("a.txt")?.1, 7);
        shelf.remove("a.txt")?;
        assert!(shelf.remove("/etc/passwd").is_err());
        assert_eq!(shelf.all().len(), 2);
        fs::remove_dir_all(folder)
    }
}

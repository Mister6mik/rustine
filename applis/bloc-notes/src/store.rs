//! Les notes sur le disque : un fichier texte chacune.

use std::{
    cmp::Reverse,
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

/// Longueur maximale d'une note, en octets.
pub const LIMIT: usize = 100_000;

/// Une note dans la liste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Nom du fichier.
    pub name: String,
    /// Première ligne.
    pub title: String,
    /// Date de modification, en secondes depuis 1970.
    pub modified: i64,
}

#[derive(Debug)]
pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Les notes, de la plus récente à la plus ancienne.
    pub fn notes(&self) -> Vec<Note> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let mut notes: Vec<_> = entries
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                number(&name)?;
                let time = entry.metadata().ok()?.modified().ok()?;
                let text = self.read(&name).ok()?;
                let title = text.lines().find(|line| !line.trim().is_empty());
                Some((
                    time,
                    Note {
                        title: title.unwrap_or("Sans titre").trim().to_owned(),
                        name,
                        modified: seconds(time),
                    },
                ))
            })
            .collect();
        notes.sort_by_key(|(time, _)| Reverse(*time));
        notes.into_iter().map(|(_, note)| note).collect()
    }

    /// Nom libre pour une nouvelle note.
    pub fn new_name(&self) -> String {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let numbers = entries.filter_map(|entry| number(entry.file_name().to_str()?));
        format!("note-{}", numbers.max().unwrap_or(0).saturating_add(1))
    }

    pub fn read(&self, name: &str) -> io::Result<String> {
        let bytes = fs::read(self.folder.join(name))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Enregistre une note. Une coupure laisse l'ancienne version ou la nouvelle, entière.
    pub fn write(&self, name: &str, text: &str) -> io::Result<()> {
        let temporary = self.folder.join("en-cours");
        let mut file = File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(temporary, self.folder.join(name))?;
        File::open(&self.folder)?.sync_all()
    }

    /// Efface une note. Ce n'est pas une erreur si elle n'a jamais été enregistrée.
    pub fn erase(&self, name: &str) -> io::Result<()> {
        match fs::remove_file(self.folder.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Numéro d'une note d'après son nom de fichier. `None` pour un autre fichier.
fn number(name: &str) -> Option<u32> {
    name.strip_prefix("note-")?.parse().ok()
}

pub fn seconds(time: SystemTime) -> i64 {
    let elapsed = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(elapsed.as_secs()).unwrap_or(0)
}

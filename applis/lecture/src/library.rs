//! L'étagère : les livres reçus par Dépôt.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::UNIX_EPOCH,
};

use appli::file;
use serde::{Deserialize, Serialize};

use crate::book::Book;

const KINDS: [&str; 2] = ["epub", "txt"];
/// Ce qui a déjà été lu, pour ne pas tout rouvrir à chaque fois.
const KEPT: &str = "etagere.json";
/// Le fichier en cours d'ouverture, et le nombre d'essais. S'il est encore là au lancement,
/// c'est peut-être ce livre qui nous a fait planter.
const READING: &str = "en-lecture";
/// Essais avant de renoncer à un livre : l'appli a pu être fermée pendant le premier.
const TRIES: u32 = 2;

/// Ce qu'on lit sur le dos d'un livre.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Card {
    pub title: String,
    pub author: String,
    pub letters: usize,
}

/// Un fichier déjà ouvert. Sans `card`, il est illisible ou verrouillé.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Known {
    size: u64,
    at: u64,
    card: Option<Card>,
}

type Shelf = BTreeMap<String, Known>;

/// Un livre de l'étagère.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// Nom du fichier.
    pub file: String,
    pub card: Card,
}

/// Ce qui est sur l'étagère, et les noms des fichiers illisibles.
type Found = (Vec<Volume>, Vec<String>);

/// L'étagère, et les fils qui lisent les fichiers.
pub struct Library {
    folder: PathBuf,
    home: PathBuf,
    /// `None` tant qu'on n'a pas fini de lire.
    found: Option<Found>,
    scan: Option<Receiver<Found>>,
    opening: Option<(String, Receiver<Option<Book>>)>,
    suspect: Suspect,
}

impl Library {
    /// L'étagère de `folder`. `home` est le dossier de l'appli.
    pub fn new(folder: PathBuf, home: PathBuf) -> Self {
        Self {
            suspect: Suspect::load(&home),
            folder,
            home,
            found: None,
            scan: None,
            opening: None,
        }
    }

    /// Regarde ce qui a changé dans le dossier.
    pub fn refresh(&mut self) {
        if self.is_busy() {
            return;
        }
        let (sender, scan) = mpsc::channel();
        let (folder, home) = (self.folder.clone(), self.home.clone());
        let suspect = self.suspect.clone();
        // Si l'appli se ferme entre-temps, plus personne n'attend la réponse.
        thread::spawn(move || sender.send(explore(&folder, &home, &suspect)));
        self.scan = Some(scan);
    }

    /// Ouvre un livre. [`Self::opened`] le donnera.
    pub fn open(&mut self, file: &str) {
        if self.is_busy() {
            return;
        }
        let (sender, opening) = mpsc::channel();
        let (path, home) = (self.folder.join(file), self.home.clone());
        let (name, suspect) = (file.to_owned(), self.suspect.clone());
        thread::spawn(move || sender.send(suspect.carefully(&home, &name, || Book::open(&path))));
        self.opening = Some((file.to_owned(), opening));
    }

    /// Relève ce qui a été trouvé. Vrai si l'étagère a changé.
    pub fn look(&mut self) -> bool {
        let found = self.scan.as_ref().map(Receiver::try_recv);
        match found {
            None | Some(Err(TryRecvError::Empty)) => false,
            Some(Err(TryRecvError::Disconnected)) => {
                self.scan = None;
                false
            }
            Some(Ok(found)) => {
                self.scan = None;
                let changed = self.found.as_ref() != Some(&found);
                self.found = Some(found);
                changed
            }
        }
    }

    /// Le livre demandé, une fois prêt, avec le nom de son fichier. `None` à l'intérieur s'il
    /// est illisible.
    pub fn opened(&mut self) -> Option<(String, Option<Book>)> {
        let (_, opening) = self.opening.as_ref()?;
        let book = match opening.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
            Ok(book) => book,
        };
        let (file, _) = self.opening.take()?;
        Some((file, book))
    }

    /// Le fichier qui s'ouvre.
    pub fn opening(&self) -> Option<&str> {
        self.opening.as_ref().map(|(file, _)| &**file)
    }

    /// Vrai si un fil travaille.
    pub fn is_busy(&self) -> bool {
        self.scan.is_some() || self.opening.is_some()
    }

    pub fn volumes(&self) -> Option<&[Volume]> {
        self.found.as_ref().map(|(volumes, _)| &**volumes)
    }

    /// Les fichiers illisibles ou verrouillés.
    pub fn refused(&self) -> &[String] {
        self.found.as_ref().map_or(&[], |(_, refused)| refused)
    }

    /// Une étagère inventée.
    #[cfg(test)]
    pub fn pretend(&mut self, volumes: Vec<Volume>) {
        self.found = Some((volumes, Vec::new()));
    }
}

/// Le livre qui était en cours d'ouverture quand l'appli s'est arrêtée.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Suspect {
    name: String,
    tries: u32,
}

impl Suspect {
    fn load(home: &Path) -> Self {
        let text = fs::read_to_string(home.join(READING)).unwrap_or_default();
        let (tries, name) = text.split_once(' ').unwrap_or_default();
        Self {
            name: name.to_owned(),
            tries: tries.parse().unwrap_or(0),
        }
    }

    /// Ouvre un livre, en notant lequel au cas où il nous ferait planter.
    fn carefully<T>(&self, home: &Path, name: &str, open: impl FnOnce() -> Option<T>) -> Option<T> {
        let tries = if self.name == name { self.tries } else { 0 };
        if tries >= TRIES {
            return None;
        }
        let mark = home.join(READING);
        if let Err(e) = fs::write(&mark, format!("{} {name}", tries + 1)) {
            eprintln!("etagere : {e}");
        }
        let opened = open();
        let _ = fs::remove_file(mark);
        opened
    }
}

/// Lit le dossier.
fn explore(folder: &Path, home: &Path, suspect: &Suspect) -> Found {
    let old = fs::read(home.join(KEPT)).unwrap_or_default();
    let old: Shelf = serde_json::from_slice(&old).unwrap_or_default();
    let mut shelf = Shelf::new();
    for (name, size, at) in files(folder) {
        let same = old.get(&name);
        let same = same.filter(|known| (known.size, known.at) == (size, at));
        let known = same.cloned().unwrap_or_else(|| {
            let card = suspect.carefully(home, &name, || {
                let book = Book::open(&folder.join(&name))?;
                Some(Card {
                    letters: book.letters(),
                    title: book.title,
                    author: book.author,
                })
            });
            Known { size, at, card }
        });
        shelf.insert(name, known);
    }
    if shelf != old {
        let text = serde_json::to_vec(&shelf).map_err(io::Error::from);
        if let Err(e) = text.and_then(|text| file::replace(&home.join(KEPT), &text)) {
            eprintln!("etagere : {e}");
        }
    }
    let (mut volumes, mut refused) = (Vec::new(), Vec::new());
    for (file, known) in shelf {
        match known.card {
            Some(card) => volumes.push(Volume { file, card }),
            None => refused.push(file),
        }
    }
    volumes.sort_by_key(|volume| volume.card.title.to_lowercase());
    (volumes, refused)
}

/// Les livres du dossier : nom, taille et date.
fn files(folder: &Path) -> Vec<(String, u64, u64)> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("fichiers recus : {e}");
            return Vec::new();
        }
    };
    let file = |entry: fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        let (_, kind) = name.rsplit_once('.')?;
        let info = entry.metadata().ok()?;
        let at = info.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        let good = KINDS.contains(&&*kind.to_ascii_lowercase()) && !name.starts_with('.');
        let at = u64::try_from(at.as_nanos()).ok()?;
        (good && info.is_file()).then_some((name, info.len(), at))
    };
    entries.flatten().filter_map(file).collect()
}

#[cfg(test)]
mod tests {
    use std::{env, process, time::Duration};

    use super::*;
    use crate::epub::sample;

    fn read(library: &mut Library) {
        library.refresh();
        while library.scan.is_some() {
            library.look();
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn files_become_books() -> io::Result<()> {
        let home = env::temp_dir().join(format!("rustine-etagere-{}", process::id()));
        let folder = home.join("recus");
        fs::create_dir_all(&folder)?;
        sample::write(&folder.join("phare.epub"), false)?;
        sample::write(&folder.join("cadenas.epub"), true)?;
        fs::write(folder.join("Le_Horla.TXT"), "Un.\n\nDeux.\n")?;
        fs::write(folder.join("vide.txt"), "\n")?;
        fs::write(folder.join("photo.jpg"), "x")?;
        fs::write(folder.join("abime.epub"), "x")?;
        let mut library = Library::new(folder.clone(), home.clone());
        read(&mut library);
        let volumes = library.volumes().unwrap_or_default();
        let titles: Vec<_> = volumes.iter().map(|v| &*v.card.title).collect();
        assert_eq!(titles, ["Le Horla", "Le phare"]);
        assert_eq!(
            library.refused(),
            ["abime.epub", "cadenas.epub", "vide.txt"]
        );

        library.open("phare.epub");
        let (file, book) = loop {
            if let Some(opened) = library.opened() {
                break opened;
            }
            thread::sleep(Duration::from_millis(1));
        };
        let book = book.unwrap_or_default();
        assert_eq!((&*file, &*book.author), ("phare.epub", "Anna Lise"));
        let titles: Vec<_> = book.chapters.iter().map(|c| &*c.title).collect();
        assert_eq!(titles, ["Le phare", "La lampe", "Le vent", "L’aube"]);

        // Un livre qui nous a fait planter deux fois n'est plus ouvert.
        fs::remove_file(home.join(KEPT))?;
        for (tries, kept) in [(1, true), (2, false)] {
            let _ = fs::remove_file(home.join(KEPT));
            fs::write(home.join(READING), format!("{tries} phare.epub"))?;
            let mut library = Library::new(folder.clone(), home.clone());
            read(&mut library);
            let refused = library.refused().contains(&"phare.epub".to_owned());
            assert_eq!(!refused, kept);
        }
        fs::remove_dir_all(home)
    }
}

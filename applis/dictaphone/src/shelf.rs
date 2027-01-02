//! Les enregistrements gardés : un fichier chacun, et leurs noms à part.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use appli::{clock::Clock, file};

use crate::tape::{self, RATE};

/// Les noms choisis, par enregistrement.
const NAMES: &str = "noms.json";

/// Un enregistrement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    /// Son début, en secondes depuis 1970. C'est aussi le nom de son fichier.
    pub start: i64,
    /// Le nom choisi.
    pub name: Option<String>,
    pub samples: u64,
}

impl Clip {
    pub fn title(&self) -> String {
        let date = || format!("Voix du {}", Clock::at(self.start).short_date());
        self.name.clone().unwrap_or_else(date)
    }

    /// Quand, et combien de temps. Sans nom choisi, le titre dit déjà le jour.
    pub fn detail(&self, now: i64) -> String {
        let when = match self.name {
            Some(_) => Clock::day(self.start, now),
            None => Clock::at(self.start).time(),
        };
        format!("{when}, {}", length(self.samples))
    }
}

/// Une durée, par exemple « 1 min 24 ».
pub fn length(samples: u64) -> String {
    let seconds = samples / u64::from(RATE);
    let (minutes, left) = (seconds / 60, seconds % 60);
    match minutes {
        0 => format!("{left} s"),
        1..60 => format!("{minutes} min {left:02}"),
        _ => format!("{} h {:02}", minutes / 60, minutes % 60),
    }
}

/// Tous les enregistrements, le dernier en premier.
pub struct Shelf {
    folder: PathBuf,
    pub clips: Vec<Clip>,
}

impl Shelf {
    pub fn open(folder: &Path) -> Self {
        let mut shelf = Self {
            folder: folder.to_owned(),
            clips: Vec::new(),
        };
        let ready = fs::create_dir_all(folder).and_then(|()| tape::recover(folder));
        if let Err(e) = ready.and_then(|()| shelf.read()) {
            eprintln!("enregistrements : {e}");
        }
        shelf
    }

    fn read(&mut self) -> io::Result<()> {
        // Des noms illisibles laissent les dates.
        let names = fs::read(self.folder.join(NAMES)).unwrap_or_default();
        let mut names: BTreeMap<i64, String> = serde_json::from_slice(&names).unwrap_or_default();
        for entry in fs::read_dir(&self.folder)? {
            let path = entry?.path();
            let stem = path.file_stem().and_then(|stem| stem.to_str());
            let start = stem.and_then(|stem| stem.parse().ok());
            if let Some(start) = start.filter(|_| path.extension().is_some_and(|e| e == "wav")) {
                self.clips.push(Clip {
                    start,
                    name: names.remove(&start),
                    samples: tape::samples(&path)?,
                });
            }
        }
        self.sort();
        Ok(())
    }

    fn sort(&mut self) {
        self.clips.sort_by_key(|clip| -clip.start);
    }

    pub fn path(&self, start: i64) -> PathBuf {
        self.folder.join(format!("{start}.wav"))
    }

    /// Un début que rien ne porte encore, même si l'horloge a reculé.
    pub fn free(&self, mut start: i64) -> i64 {
        while self.path(start).exists() {
            start += 1;
        }
        start
    }

    /// Ajoute un enregistrement qui vient d'être gardé.
    pub fn add(&mut self, start: i64) -> io::Result<()> {
        self.clips.push(Clip {
            start,
            name: None,
            samples: tape::samples(&self.path(start))?,
        });
        self.sort();
        Ok(())
    }

    /// Change un nom. Vide, il redevient la date.
    pub fn rename(&mut self, start: i64, name: &str) -> io::Result<()> {
        let clip = self.clips.iter_mut().find(|clip| clip.start == start);
        if let Some(clip) = clip {
            clip.name = (!name.is_empty()).then(|| name.to_owned());
        }
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let names = self.clips.iter();
        let names = names.filter_map(|clip| Some((clip.start, clip.name.as_deref()?)));
        let names: BTreeMap<_, _> = names.collect();
        file::replace(&self.folder.join(NAMES), &serde_json::to_vec(&names)?)
    }

    /// Retire un enregistrement de la liste. Son fichier reste, jusqu'à [`Self::erase`].
    pub fn take(&mut self, start: i64) -> Option<Clip> {
        let index = self.clips.iter().position(|clip| clip.start == start)?;
        Some(self.clips.remove(index))
    }

    pub fn put_back(&mut self, clip: Clip) {
        self.clips.push(clip);
        self.sort();
    }

    /// Efface pour de bon un enregistrement retiré.
    pub fn erase(&self, clip: &Clip) -> io::Result<()> {
        fs::remove_file(self.path(clip.start))?;
        self.save()
    }
}

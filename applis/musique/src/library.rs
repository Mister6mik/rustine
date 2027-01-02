//! La collection : les fichiers reçus, rangés en disques, et leurs pochettes.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::UNIX_EPOCH,
};

use appli::{canvas::Picture, file, theme::Rgb};
use serde::{Deserialize, Serialize};
use zune_jpeg::{
    JpegDecoder,
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
};

use crate::record::{self, Tags};

const KINDS: [&str; 9] = [
    "mp3", "flac", "m4a", "m4b", "mp4", "aac", "ogg", "oga", "wav",
];
/// Ce qui a déjà été lu, pour ne pas tout relire à chaque fois.
const KEPT: &str = "collection.json";
/// Le fichier en cours de lecture. S'il est encore là au lancement, c'est lui qui nous a fait
/// planter : on ne le relira pas.
const READING: &str = "en-lecture";
/// Une pochette plus grande n'est pas décodée.
const WIDEST: usize = 3000;
/// Titres d'un disque où chercher sa pochette.
const TRIED: usize = 3;
/// Côtés des pochettes, en pixels : 240 et 120 unités sur l'écran du Wiko.
const LARGE: usize = 480;
const SMALL: usize = 240;

/// Un fichier déjà lu. Sans `tags`, il ne peut pas être joué.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Known {
    size: u64,
    at: u64,
    tags: Option<Tags>,
}

type Book = BTreeMap<String, Known>;

/// Un titre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// Nom du fichier.
    pub file: String,
    pub title: String,
    pub artist: String,
    pub seconds: u32,
}

/// Un disque, dans l'ordre de ses titres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disc {
    pub title: String,
    pub artist: String,
    pub tracks: Vec<Track>,
}

/// Une pochette, en petit pour la collection et en grand pour l'écoute.
#[derive(Clone, Debug)]
pub struct Cover {
    pub small: Picture,
    pub large: Picture,
}

/// Ce que la lecture du dossier trouve peu à peu.
enum Found {
    Discs(Vec<Disc>),
    /// La pochette de ce disque.
    Cover(String, Arc<Cover>),
}

/// La collection, et le fil qui la lit.
pub struct Library {
    folder: PathBuf,
    home: PathBuf,
    /// `None` tant qu'on n'a pas fini de lire.
    discs: Option<Vec<Disc>>,
    covers: BTreeMap<String, Arc<Cover>>,
    found: Option<Receiver<Found>>,
}

impl Library {
    /// La collection de `folder`. `home` est le dossier de l'appli.
    pub fn new(folder: PathBuf, home: PathBuf) -> Self {
        Self {
            folder,
            home,
            discs: None,
            covers: BTreeMap::new(),
            found: None,
        }
    }

    /// Regarde ce qui a changé dans le dossier.
    pub fn refresh(&mut self) {
        if self.found.is_some() {
            return;
        }
        let (sender, found) = mpsc::channel();
        let (folder, home) = (self.folder.clone(), self.home.clone());
        let known: Vec<_> = self.covers.keys().cloned().collect();
        thread::spawn(move || explore(&folder, &home, &known, &sender));
        self.found = Some(found);
    }

    /// Relève ce qui a été trouvé. Vrai si quelque chose a changé.
    pub fn look(&mut self) -> bool {
        let mut changed = false;
        while let Some(found) = &self.found {
            match found.try_recv() {
                Ok(Found::Discs(discs)) => {
                    changed |= self.discs.as_ref() != Some(&discs);
                    self.discs = Some(discs);
                }
                Ok(Found::Cover(disc, cover)) => {
                    self.covers.insert(disc, cover);
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.found = None,
            }
        }
        changed
    }

    /// Vrai si la lecture n'est pas finie.
    pub fn is_reading(&self) -> bool {
        self.found.is_some()
    }

    pub fn discs(&self) -> Option<&[Disc]> {
        self.discs.as_deref()
    }

    pub fn cover(&self, disc: &str) -> Option<&Arc<Cover>> {
        self.covers.get(disc)
    }

    /// Une collection inventée.
    #[cfg(test)]
    pub fn pretend(&mut self, discs: Vec<Disc>) {
        self.discs = Some(discs);
    }

    pub fn path(&self, file: &str) -> PathBuf {
        self.folder.join(file)
    }
}

/// Lit le dossier, puis les pochettes qui ne sont pas dans `known`.
fn explore(folder: &Path, home: &Path, known: &[String], found: &Sender<Found>) {
    let old = fs::read(home.join(KEPT)).unwrap_or_default();
    let mut old: Book = serde_json::from_slice(&old).unwrap_or_default();
    let before = old.clone();
    let culprit = fs::read_to_string(home.join(READING)).unwrap_or_default();
    let mut book = Book::new();
    for (name, size, at) in files(folder) {
        let same = old
            .remove(&name)
            .filter(|known| (known.size, known.at) == (size, at));
        let known = same.unwrap_or_else(|| Known {
            size,
            at,
            tags: (name != culprit)
                .then(|| carefully(home, &name, || record::tags(&folder.join(&name))))
                .flatten(),
        });
        book.insert(name, known);
    }
    let discs = sorted(&book);
    if book != before {
        let text = serde_json::to_vec(&book).map_err(io::Error::from);
        if let Err(e) = text.and_then(|text| file::replace(&home.join(KEPT), &text)) {
            eprintln!("collection : {e}");
        }
    }
    let _ = fs::remove_file(home.join(READING));
    if found.send(Found::Discs(discs.clone())).is_err() {
        return;
    }
    for disc in discs.iter().filter(|disc| !known.contains(&disc.title)) {
        // Tous les titres d'un disque ont en général la même.
        let tracks = disc.tracks.iter().take(TRIED);
        let cover = tracks
            .filter(|track| track.file != culprit)
            .find_map(|track| carefully(home, &track.file, || cover(&folder.join(&track.file))));
        if let Some(cover) = cover
            && found
                .send(Found::Cover(disc.title.clone(), Arc::new(cover)))
                .is_err()
        {
            return;
        }
    }
}

/// Lit un fichier, en notant lequel au cas où il nous ferait planter.
fn carefully<T>(home: &Path, name: &str, read: impl FnOnce() -> T) -> T {
    let mark = home.join(READING);
    if let Err(e) = fs::write(&mark, name) {
        eprintln!("collection : {e}");
    }
    let read = read();
    let _ = fs::remove_file(mark);
    read
}

/// Les fichiers de musique du dossier : nom, taille et date.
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

/// Range les titres en disques.
fn sorted(book: &Book) -> Vec<Disc> {
    let mut groups: BTreeMap<String, Vec<(&String, &Tags)>> = BTreeMap::new();
    for (name, known) in book {
        let Some(tags) = &known.tags else {
            continue;
        };
        // Sans nom de disque : celui de l'artiste, et sinon une pile à part.
        let names = [&tags.album, &tags.band, &tags.artist];
        let disc = names.into_iter().find(|name| !name.is_empty());
        let disc = disc.map_or_else(|| "En vrac".to_owned(), Clone::clone);
        groups.entry(disc).or_default().push((name, tags));
    }
    let mut discs: Vec<_> = groups
        .into_iter()
        .map(|(title, mut tracks)| {
            tracks.sort_by(|(a, x), (b, y)| x.place.cmp(&y.place).then_with(|| a.cmp(b)));
            let artist = common(tracks.iter().map(|(_, tags)| {
                if tags.band.is_empty() {
                    &*tags.artist
                } else {
                    &*tags.band
                }
            }));
            let tracks = tracks.into_iter().map(|(file, tags)| Track {
                file: file.clone(),
                title: if tags.title.is_empty() {
                    let stem = file.rsplit_once('.').map_or(&**file, |(stem, _)| stem);
                    stem.replace('_', " ")
                } else {
                    tags.title.clone()
                },
                artist: tags.artist.clone(),
                seconds: tags.seconds,
            });
            Disc {
                // Le nom de l'artiste n'est pas à écrire deux fois.
                artist: if artist == title {
                    String::new()
                } else {
                    artist
                },
                title,
                tracks: tracks.collect(),
            }
        })
        .collect();
    discs.sort_by_key(|disc| disc.title.to_lowercase());
    discs
}

/// Le nom que tous partagent.
fn common<'a>(mut names: impl Iterator<Item = &'a str>) -> String {
    let first = names.next().unwrap_or_default();
    if names.all(|name| name == first) {
        first.to_owned()
    } else {
        "Plusieurs artistes".to_owned()
    }
}

fn cover(path: &Path) -> Option<Cover> {
    let image = record::cover(path)?;
    let (pixels, width) = if image.starts_with(b"\x89PNG") {
        read_png(&image)?
    } else {
        read_jpeg(&image)?
    };
    Some(Cover {
        small: Picture::square(&pixels, width, SMALL)?,
        large: Picture::square(&pixels, width, LARGE)?,
    })
}

fn read_jpeg(bytes: &[u8]) -> Option<(Vec<Rgb>, usize)> {
    let options = DecoderOptions::default()
        .set_max_width(WIDEST)
        .set_max_height(WIDEST)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let pixels = decoder.decode().ok()?;
    let width = usize::from(decoder.info()?.width);
    Some((pixels.as_chunks().0.to_vec(), width))
}

fn read_png(bytes: &[u8]) -> Option<(Vec<Rgb>, usize)> {
    let mut decoder = png::Decoder::new(io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    if width > WIDEST || height > WIDEST {
        return None;
    }
    let mut bytes = vec![0; reader.output_buffer_size()?];
    reader.next_frame(&mut bytes).ok()?;
    let step = reader.output_color_type().0.samples();
    let pixels = bytes.chunks_exact(step).map(|pixel| match pixel {
        [red, green, blue, ..] => [*red, *green, *blue],
        [gray, ..] => [*gray; 3],
        [] => [0; 3],
    });
    Some((pixels.collect(), width))
}

#[cfg(test)]
mod tests {
    use std::{env, process, time::Duration};

    use super::*;
    use crate::record::sample;

    fn read(library: &mut Library) {
        library.refresh();
        while library.is_reading() {
            library.look();
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn files_become_discs_with_their_covers() -> io::Result<()> {
        let home = env::temp_dir().join(format!("rustine-collection-{}", process::id()));
        let folder = home.join("recus");
        fs::create_dir_all(&folder)?;
        let mut library = Library::new(folder.clone(), home.clone());
        read(&mut library);
        assert_eq!(library.discs(), Some(&[][..]));

        for name in ["grues.mp3", "train.flac", "ecume.m4a", "galets.ogg"] {
            fs::copy(sample(name), folder.join(name))?;
        }
        fs::write(folder.join("lettre.txt"), "bonjour")?;
        fs::write(folder.join("faux.mp3"), "bonjour")?;
        read(&mut library);
        let discs = library.discs().unwrap_or_default().to_vec();
        let names: Vec<_> = discs
            .iter()
            .map(|disc| (&*disc.title, &*disc.artist))
            .collect();
        assert_eq!(
            names,
            [
                ("Marée haute", "Onde bleue"),
                ("Quai 7", "Quartet de minuit")
            ]
        );
        let titles = discs.iter().flat_map(|disc| &disc.tracks);
        let titles: Vec<_> = titles.map(|track| &*track.title).collect();
        assert_eq!(
            titles,
            ["Écume", "Galets", "Premier train", "Les grues dansent"]
        );
        // Le premier titre n'a pas d'image, le second si.
        assert!(library.cover("Quai 7").is_some());
        assert!(library.cover("Marée haute").is_none());

        // Un fichier qui nous a fait planter n'est pas relu.
        fs::remove_file(home.join(KEPT))?;
        fs::write(home.join(READING), "ecume.m4a")?;
        read(&mut library);
        let discs = library.discs().unwrap_or_default();
        assert_eq!(discs.iter().map(|disc| disc.tracks.len()).sum::<usize>(), 3);
        fs::remove_dir_all(home)
    }

    #[test]
    fn both_kinds_of_images_are_read() -> io::Result<()> {
        let image = fs::read(sample("cover.png"))?;
        let (pixels, width) = read_png(&image).unwrap_or_default();
        assert_eq!((pixels.len(), width), (60_000, 300));
        let jpeg = record::cover(&sample("grues.mp3")).unwrap_or_default();
        let (same, width) = read_jpeg(&jpeg).unwrap_or_default();
        assert_eq!((same.len(), width), (60_000, 300));
        let far = |a: &Rgb, b: &Rgb| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 40);
        let wrong = pixels.iter().zip(&same).filter(|(a, b)| far(a, b)).count();
        assert!(wrong < 1000, "{wrong}");
        Ok(())
    }
}

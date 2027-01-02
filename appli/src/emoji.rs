//! Les émojis : des petits dessins en couleur, lus dans un fichier du système.
//!
//! Aucune des polices ne les a. Le fichier est trop gros pour être dans chaque appli : elles
//! partagent celui de `/etc/emojis`, et n'en lisent que ce qu'elles montrent. Sans lui, un émoji
//! reste un blanc. `appli/emojis/fabriquer.py` le fabrique et décrit son format.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::{
    collections::HashMap,
    env,
    fs::File,
    io::{self, Read},
    os::unix::fs::FileExt,
};

/// Octets du nom d'un émoji, au plus.
const NAME: usize = 32;
/// Côté d'un dessin dans le fichier, en pixels.
const SIDE: usize = 48;
/// Couleurs d'un dessin.
const COLORS: usize = 32;
/// Octets d'un dessin.
const DRAWING: usize = COLORS * 4 + SIDE * SIDE;
/// Bien plus que d'émojis : un fichier abîmé ne doit pas remplir la mémoire.
const MOST: usize = 10_000;
/// Dessins gardés en mémoire, déjà à la bonne taille.
const KEPT: usize = 256;
/// Pris pour un émoji plus récent que le fichier.
const UNKNOWN: &str = "❔";

/// Un pixel : rouge, vert, bleu, opacité.
pub type Pixel = [u8; 4];

/// Ce par quoi un texte commence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Une lettre de la police.
    Letter(char),
    /// Un émoji, par son rang dans le fichier.
    Emoji(usize),
    /// Un signe qui ne se montre pas.
    Nothing,
}

/// Vrai pour un signe qui en modifie un autre, et qui n'a rien à montrer seul.
const fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}'
    )
}

/// Un nom, complété par des zéros.
type Name = [u8; NAME];

/// Ajoute une lettre à un nom. Faux s'il est plein.
fn push(name: &mut Name, length: &mut usize, c: char) -> bool {
    let mut bytes = [0; 4];
    let bytes = c.encode_utf8(&mut bytes).as_bytes();
    let Some(place) = name.get_mut(*length..*length + bytes.len()) else {
        return false;
    };
    place.copy_from_slice(bytes);
    *length += bytes.len();
    true
}

/// Le fichier des émojis, ouvert au premier rencontré.
#[derive(Default)]
pub struct Emojis {
    /// Vrai si l'ouverture a déjà été essayée.
    tried: bool,
    file: Option<File>,
    /// Les noms, triés.
    names: Vec<Name>,
    cache: HashMap<(usize, usize), Vec<Pixel>>,
}

impl Emojis {
    /// Lit la liste d'un fichier.
    fn open(path: &std::ffi::OsStr) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let mut count = [0; 4];
        file.read_exact(&mut count)?;
        let count = u32::from_le_bytes(count) as usize;
        if count > MOST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; count * NAME];
        file.read_exact(&mut bytes)?;
        let (names, _) = bytes.as_chunks::<NAME>();
        Ok(Self {
            tried: true,
            names: names.to_vec(),
            file: Some(file),
            cache: HashMap::new(),
        })
    }

    fn prepare(&mut self) {
        if !self.tried {
            // Un essai sur un ordinateur dit où est le sien.
            let path = env::var_os("RUSTINE_EMOJIS").unwrap_or_else(|| "/etc/emojis".into());
            *self = Self::open(&path).unwrap_or_default();
            self.tried = true;
        }
    }

    fn place(&self, name: &str) -> Option<usize> {
        let mut wanted = [0; NAME];
        wanted
            .get_mut(..name.len())?
            .copy_from_slice(name.as_bytes());
        self.names.binary_search(&wanted).ok()
    }

    /// Ce par quoi commence un texte, et combien d'octets cela prend. `drawn` dit si la police a
    /// une lettre pour le premier signe.
    pub fn first(&mut self, text: &str, drawn: impl Fn(char) -> bool) -> Option<(Piece, usize)> {
        let first = text.chars().next()?;
        let letter = (Piece::Letter(first), first.len_utf8());
        let rest = text.get(first.len_utf8()..).unwrap_or_default();
        // « 1 » n'est une touche que suivi de ces signes, et « © » reste une lettre sans eux.
        let dressed = rest.starts_with(['\u{fe0f}', '\u{20e3}']);
        if first < '\u{200b}' && !dressed {
            return Some(letter);
        }
        if is_hidden(first) {
            return Some((Piece::Nothing, first.len_utf8()));
        }
        if !dressed && drawn(first) {
            return Some(letter);
        }
        self.prepare();
        if let Some(found) = self.longest(text) {
            return Some(found);
        }
        if matches!(first, '\u{1f300}'..='\u{1faff}')
            && let Some(place) = self.place(UNKNOWN)
        {
            return Some((Piece::Emoji(place), first.len_utf8()));
        }
        Some(letter)
    }

    /// Le plus long émoji au début du texte : une famille, plutôt que son premier parent.
    fn longest(&self, text: &str) -> Option<(Piece, usize)> {
        let (mut name, mut length) = ([0; NAME], 0);
        let mut found = None;
        for (at, c) in text.char_indices() {
            let end = at + c.len_utf8();
            if is_hidden(c) && c != '\u{200d}' {
                // La teinte ou la variante du dessin déjà trouvé.
                if let Some((_, taken)) = &mut found
                    && *taken == at
                {
                    *taken = end;
                }
                continue;
            }
            if !push(&mut name, &mut length, c) {
                break;
            }
            let place = self.names.partition_point(|known| *known < name);
            let Some(next) = self.names.get(place) else {
                break;
            };
            if *next == name {
                found = Some((Piece::Emoji(place), end));
            } else if next.get(..length) != name.get(..length) {
                break;
            }
        }
        found
    }

    /// Un émoji de `side` pixels de côté, ligne par ligne.
    pub fn drawing(&mut self, place: usize, side: usize) -> &[Pixel] {
        let key = (place, side);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= KEPT {
                self.cache.clear();
            }
            let drawing = self.read(place).map(|big| resized(&big, side));
            self.cache.insert(key, drawing.unwrap_or_default());
        }
        self.cache.get(&key).map_or(&[], Vec::as_slice)
    }

    fn read(&self, place: usize) -> Option<Vec<Pixel>> {
        let start = 4 + self.names.len() * NAME + place * DRAWING;
        let mut bytes = vec![0; DRAWING];
        let file = self.file.as_ref()?;
        file.read_exact_at(&mut bytes, start as u64).ok()?;
        let (colors, pixels) = bytes.split_at_checked(COLORS * 4)?;
        let (colors, _) = colors.as_chunks::<4>();
        let color = |index: &u8| colors.get(usize::from(*index)).copied().unwrap_or_default();
        Some(pixels.iter().map(color).collect())
    }
}

/// Change la taille d'un dessin : chaque pixel est la moyenne de neuf points.
fn resized(big: &[Pixel], side: usize) -> Vec<Pixel> {
    const POINTS: usize = 3;
    let from = |at: usize, point: usize| {
        (2 * (at * POINTS + point) + 1) * SIDE / (2 * side.max(1) * POINTS)
    };
    let mut small = Vec::with_capacity(side * side);
    for row in 0..side {
        for column in 0..side {
            let mut sum = [0_usize; 4];
            for y in 0..POINTS {
                for x in 0..POINTS {
                    let place = from(row, y) * SIDE + from(column, x);
                    let [red, green, blue, alpha] =
                        big.get(place).copied().unwrap_or_default().map(usize::from);
                    // Un pixel invisible ne doit pas donner sa couleur.
                    for (sum, value) in sum.iter_mut().zip([red, green, blue, 255]) {
                        *sum += value * alpha;
                    }
                }
            }
            let [_, _, _, all] = sum;
            let opacity = all / 255;
            let [red, green, blue, _] = sum.map(|value| (value / opacity.max(1)) as u8);
            small.push([red, green, blue, (opacity / (POINTS * POINTS)) as u8]);
        }
    }
    small
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{fs, process};

    use super::*;

    /// Un fichier où chaque émoji est un carré d'une seule couleur.
    pub(crate) fn sample(test: &str, names: &[&str]) -> io::Result<Emojis> {
        let mut names = names.to_vec();
        names.sort_unstable();
        let mut bytes = (names.len() as u32).to_le_bytes().to_vec();
        for name in &names {
            let mut padded = name.as_bytes().to_vec();
            padded.resize(NAME, 0);
            bytes.extend(padded);
        }
        for red in (0_u8..).take(names.len()) {
            bytes.extend([red, 200, 0, 255]);
            bytes.resize(bytes.len() + DRAWING - 4, 0);
        }
        let path = env::temp_dir().join(format!("rustine-emojis-{test}-{}", process::id()));
        fs::write(&path, bytes)?;
        let emojis = Emojis::open(path.as_os_str());
        fs::remove_file(path)?;
        emojis
    }

    /// Les morceaux d'un texte, dont la police n'a que les lettres d'avant U+2100.
    fn pieces(emojis: &mut Emojis, mut text: &str) -> Vec<Piece> {
        let mut found = Vec::new();
        while let Some((piece, length)) = emojis.first(text, |c| c < '\u{2100}') {
            found.push(piece);
            text = text.get(length..).unwrap_or_default();
        }
        found
    }

    #[test]
    fn the_longest_wins_and_the_rest_is_hidden() -> io::Result<()> {
        use Piece::{Emoji, Letter, Nothing};
        let family = "👩\u{200d}👧";
        let mut emojis = sample(
            "noms",
            &["1\u{20e3}", "©", "❔", "❤", "👍", "👧", "👩", family],
        )?;
        let place = |name| emojis.place(name).map(Emoji);
        let (key, heart, unknown) = (place("1\u{20e3}"), place("❤"), place("❔"));
        let (thumb, girl, both) = (place("👍"), place("👧"), place(family));
        let mut read = |text| -> Vec<Option<Piece>> {
            pieces(&mut emojis, text).into_iter().map(Some).collect()
        };
        assert_eq!(read("a👍🏽!"), [Some(Letter('a')), thumb, Some(Letter('!'))]);
        assert_eq!(read("❤\u{fe0f}❤"), [heart, heart]);
        assert_eq!(read("1\u{fe0f}\u{20e3}1"), [key, Some(Letter('1'))]);
        assert_eq!(read("👩🏽\u{200d}👧🏽👧"), [both, girl]);
        assert_eq!(read("©"), [Some(Letter('©'))]);
        // Une famille inconnue se montre une personne après l'autre.
        assert_eq!(read("👧\u{200d}👧"), [girl, Some(Nothing), girl]);
        assert_eq!(read("🦖"), [unknown]);
        Ok(())
    }

    #[test]
    fn drawings_change_size() -> io::Result<()> {
        let mut emojis = sample("tailles", &["👍", "👧"])?;
        for side in [1, 30, 48, 75] {
            let drawing = emojis.drawing(1, side);
            assert_eq!(drawing.len(), side * side);
            assert!(drawing.iter().all(|pixel| *pixel == [1, 200, 0, 255]));
        }
        assert_eq!(emojis.drawing(7, 30).len(), 0);
        // Sans fichier, c'est à la police de se débrouiller.
        let mut none = Emojis {
            tried: true,
            ..Emojis::default()
        };
        assert_eq!(none.first("👍", |_| false), Some((Piece::Letter('👍'), 4)));
        Ok(())
    }
}

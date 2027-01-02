//! Sépare le son d'une radio et les titres glissés dedans, à la façon de Shoutcast.

use std::num::NonZeroUsize;

/// Lettres gardées d'un titre.
const LONGEST: usize = 120;

/// Ce qu'on attend ensuite.
#[derive(Debug)]
enum Next {
    /// Encore autant d'octets de son.
    Sound(usize),
    /// La taille du titre, en paquets de seize octets.
    Length,
    /// Encore autant d'octets de titre.
    Title(usize),
}

/// Ce qui arrive d'une radio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Sound(Vec<u8>),
    /// Vide quand la radio ne dit plus ce qu'elle joue.
    Title(String),
}

/// Suit le fil d'une radio, quelle que soit la taille des morceaux reçus.
#[derive(Debug)]
pub struct Tape {
    every: Option<NonZeroUsize>,
    next: Next,
    title: Vec<u8>,
}

impl Tape {
    pub fn new(every: Option<NonZeroUsize>) -> Self {
        Self {
            every,
            next: Next::Sound(every.map_or(0, NonZeroUsize::get)),
            title: Vec::new(),
        }
    }

    /// Découpe ce morceau, et confie chaque partie à `keep`. S'arrête dès qu'il répond faux.
    pub fn cut(&mut self, mut bytes: &[u8], mut keep: impl FnMut(Piece) -> bool) -> bool {
        let Some(every) = self.every else {
            return bytes.is_empty() || keep(Piece::Sound(bytes.to_vec()));
        };
        while let Some((first, rest)) = bytes.split_first() {
            match &mut self.next {
                Next::Sound(left) => {
                    let (sound, rest) = bytes.split_at(bytes.len().min(*left));
                    *left -= sound.len();
                    if *left == 0 {
                        self.next = Next::Length;
                    }
                    bytes = rest;
                    if !keep(Piece::Sound(sound.to_vec())) {
                        return false;
                    }
                }
                Next::Length => {
                    bytes = rest;
                    self.title.clear();
                    // Zéro : le titre n'a pas changé.
                    self.next = if *first == 0 {
                        Next::Sound(every.get())
                    } else {
                        Next::Title(usize::from(*first) * 16)
                    };
                }
                Next::Title(left) => {
                    let (title, rest) = bytes.split_at(bytes.len().min(*left));
                    *left -= title.len();
                    self.title.extend(title);
                    bytes = rest;
                    if *left == 0 {
                        self.next = Next::Sound(every.get());
                        if let Some(title) = title_in(&self.title)
                            && !keep(Piece::Title(title))
                        {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }
}

/// Lit `StreamTitle='Artiste - Morceau';`.
fn title_in(bytes: &[u8]) -> Option<String> {
    // Beaucoup de vieilles radios écrivent encore en latin-1, où chaque octet est une lettre.
    let text = str::from_utf8(bytes).map_or_else(
        |_| bytes.iter().map(|byte| char::from(*byte)).collect(),
        str::to_owned,
    );
    let (_, title) = text.split_once("StreamTitle='")?;
    // Un titre peut contenir une apostrophe, mais pas la fin.
    let (title, _) = title.split_once("';")?;
    let clean: String = title
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST)
        .collect();
    let clean = clean.trim().trim_matches('-').trim();
    Some(clean.replacen(" - ", ", ", 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(title: &[u8]) -> Vec<u8> {
        let size = title.len().div_ceil(16);
        let mut out = vec![u8::try_from(size).unwrap_or(0)];
        out.extend(title);
        out.resize(1 + size * 16, 0);
        out
    }

    #[test]
    fn titles_come_out_whatever_the_pieces() {
        let mut all = b"abcd".to_vec();
        all.extend(block(
            "StreamTitle='Quartet de minuit - L'été';StreamUrl='';".as_bytes(),
        ));
        all.extend(b"efgh\0ijkl");
        all.extend(block(b"StreamTitle='\xe9t\xe9';"));
        all.extend(b"mn");
        for size in [1, 3, 7, 1000] {
            let mut tape = Tape::new(NonZeroUsize::new(4));
            let (mut sound, mut titles) = (Vec::new(), Vec::new());
            for piece in all.chunks(size) {
                let went_on = tape.cut(piece, |piece| {
                    match piece {
                        Piece::Sound(bytes) => sound.extend(bytes),
                        Piece::Title(title) => titles.push(title),
                    }
                    true
                });
                assert!(went_on);
            }
            assert_eq!(sound, b"abcdefghijklmn");
            assert_eq!(titles, ["Quartet de minuit, L'été", "été"]);
        }
    }

    #[test]
    fn a_radio_without_titles_is_all_sound() {
        let mut heard = Vec::new();
        Tape::new(None).cut(b"bonjour", |piece| {
            heard.push(piece);
            true
        });
        assert_eq!(heard, [Piece::Sound(b"bonjour".to_vec())]);
        assert_eq!(title_in(b"StreamTitle=' - ';"), Some(String::new()));
        assert_eq!(title_in(b"n'importe quoi"), None);
    }
}

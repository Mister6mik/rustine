//! Un livre ouvert : des chapitres, et leurs paragraphes.

use std::{fs, path::Path};

use crate::{epub, plain};

/// Au-delà, ce n'est pas un livre, ou il ne tiendrait pas dans la mémoire du téléphone.
const LARGEST: u64 = 100_000_000;
const LARGEST_TEXT: u64 = 12_000_000;

/// Ce qu'est un morceau de texte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Heading,
    Paragraph,
    /// Une ligne qui suit la précédente sans espace : un vers, une adresse.
    Line,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    pub blocks: Vec<Block>,
}

impl Chapter {
    /// Ses lettres. Chaque morceau en compte une de plus, pour le passage au suivant.
    pub fn letters(&self) -> usize {
        let letters = |block: &Block| block.text.chars().count() + 1;
        self.blocks.iter().map(letters).sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    pub title: String,
    pub author: String,
    pub chapters: Vec<Chapter>,
}

impl Book {
    pub fn letters(&self) -> usize {
        self.chapters.iter().map(Chapter::letters).sum()
    }

    /// Ouvre un fichier. `None` s'il est illisible, verrouillé ou vide.
    pub fn open(path: &Path) -> Option<Self> {
        let size = fs::metadata(path).ok()?.len();
        let epub = path.extension()?.eq_ignore_ascii_case("epub");
        if size > if epub { LARGEST } else { LARGEST_TEXT } {
            return None;
        }
        let mut book = if epub {
            epub::read(path)?
        } else {
            plain::read(&fs::read(path).ok()?)
        };
        book.chapters.retain(|chapter| !chapter.blocks.is_empty());
        if book.title.is_empty() {
            let name = path.file_stem()?.to_string_lossy();
            book.title = name.replace('_', " ");
        }
        // Sans chapitres, l'en-tête montre le titre du livre.
        if let [only] = &mut *book.chapters {
            only.title.clone_from(&book.title);
        }
        for (number, chapter) in (1..).zip(&mut book.chapters) {
            if chapter.title.is_empty() {
                chapter.title = format!("Partie {number}");
            }
        }
        (!book.chapters.is_empty()).then_some(book)
    }
}

/// Un texte sur une ligne, avec les espaces insécables du français : ni « ! » ni « » » ne
/// commencent une ligne.
pub fn tidy(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut space = false;
    for letter in text.chars() {
        match letter {
            // Une coupure possible, que nous ne faisons pas.
            '\u{ad}' | '\u{200b}' | '\u{feff}' => {}
            '\u{a0}' | '\u{202f}' | '\u{2007}' | '\u{2009}' => {
                space = false;
                if !clean.ends_with('\u{a0}') {
                    clean.push('\u{a0}');
                }
            }
            letter if letter.is_whitespace() || letter.is_control() => {
                space = !clean.is_empty() && !clean.ends_with(['\u{a0}', ' ']);
            }
            letter => {
                if std::mem::take(&mut space) {
                    let stuck = matches!(letter, '!' | '?' | ';' | ':' | '»')
                        || clean.ends_with(['«', '—']);
                    clean.push(if stuck { '\u{a0}' } else { ' ' });
                }
                clean.push(letter);
            }
        }
    }
    clean.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_follow_french_rules() {
        assert_eq!(
            tidy("  Vrai\n  ment ?  « Oui »\u{202f}! co\u{ad}upe  "),
            "Vrai ment\u{a0}? «\u{a0}Oui\u{a0}»\u{a0}! coupe"
        );
        assert_eq!(tidy(" \u{a0}\n "), "");
    }
}

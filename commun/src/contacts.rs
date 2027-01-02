//! Le carnet de contacts : un seul pour tout le téléphone.
//!
//! Il appartient au système. Les applis de son groupe le lisent et le remplacent, et ce que
//! l'une change se voit dans l'autre. C'est du texte qui se lit sans elles : `# 2 Lou Marée`,
//! puis un numéro par ligne.

use std::{
    cmp::Reverse,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use crate::messages::{dialled, national};

/// Dossier du carnet.
pub const FOLDER: &str = "/data/carnet";
/// Groupe des applis qui s'en servent.
pub const GROUP: u32 = 9004;
/// Personnes, au plus, et numéros par personne.
pub const MOST: usize = 1000;
/// Voir [`MOST`].
pub const MOST_NUMBERS: usize = 5;
/// Lettres d'un nom, au plus.
pub const LONGEST_NAME: usize = 40;
/// Couleurs d'affiche.
pub const COLORS: u8 = 4;
/// Un fichier plus gros n'est pas un carnet.
const SIZE_MAX: u64 = 1 << 20;

/// Le fichier du carnet.
#[must_use]
pub fn path() -> PathBuf {
    Path::new(FOLDER).join("contacts.txt")
}

/// Une personne.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    /// Son nom.
    pub name: String,
    /// La couleur de son affiche, de 0 à 3.
    pub color: u8,
    /// Ses numéros, sans espaces.
    pub numbers: Vec<String>,
}

/// Relit le carnet, dans l'ordre des noms. Une ligne abîmée est ignorée.
#[must_use]
pub fn parse(text: &str) -> Vec<Contact> {
    let mut contacts: Vec<Contact> = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("# ") {
            if contacts.len() >= MOST {
                break;
            }
            let (color, name) = title.split_once(' ').unwrap_or(("", title));
            let (color, name) = match color.parse::<u8>() {
                Ok(color) => (color % COLORS, name),
                Err(_) => (0, title),
            };
            contacts.push(Contact {
                name: name.chars().take(LONGEST_NAME).collect(),
                color,
                numbers: Vec::new(),
            });
        } else if let Some(contact) = contacts.last_mut()
            && let Some(number) = dialled(line)
            && contact.numbers.len() < MOST_NUMBERS
        {
            contact.numbers.push(number);
        }
    }
    contacts.sort_by_key(|contact| sorted(&contact.name));
    contacts
}

/// Le carnet en toutes lettres.
#[must_use]
pub fn to_text(contacts: &[Contact]) -> String {
    let mut text = String::new();
    for contact in contacts {
        let name = contact.name.replace(char::is_control, " ");
        let color = contact.color;
        text.extend(["# ", &color.to_string(), " ", &name, "\n"]);
        for number in &contact.numbers {
            text.extend([number, "\n"]);
        }
    }
    text
}

/// Relit le carnet gardé.
///
/// # Errors
///
/// S'il est illisible, ou si ce n'est pas un simple fichier. Absent, il ne contient personne.
pub fn read(path: &Path) -> io::Result<Vec<Contact>> {
    // Une appli peut mettre n'importe quoi à cette place : ouvrir un tube bloquerait.
    match path.symlink_metadata() {
        Ok(info) if !info.is_file() => return Err(io::Error::other("ce n'est pas un fichier")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Ok(_) => {}
        Err(e) => return Err(e),
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(SIZE_MAX).read_to_end(&mut bytes)?;
    Ok(parse(&String::from_utf8_lossy(&bytes)))
}

/// La personne qui a ce numéro.
#[must_use]
pub fn of<'a>(contacts: &'a [Contact], number: &str) -> Option<&'a Contact> {
    let wanted = national(number);
    contacts
        .iter()
        .find(|contact| contact.numbers.iter().any(|n| national(n) == wanted))
}

/// La couleur la moins portée, pour une nouvelle personne.
#[must_use]
pub fn next_color(contacts: &[Contact]) -> u8 {
    let worn = |color: u8| contacts.iter().filter(|c| c.color == color).count();
    let rarest = (0..COLORS).max_by_key(|color| (Reverse(worn(*color)), Reverse(*color)));
    rarest.unwrap_or(0)
}

/// Un nom sans accents ni majuscules, pour ranger et pour chercher.
#[must_use]
pub fn sorted(name: &str) -> String {
    let plain = |c: char| match c {
        'à' | 'â' | 'ä' | 'á' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' => 'i',
        'ô' | 'ö' | 'ó' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        c => c,
    };
    name.chars()
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOK: &str = "# 1 Émile Quai\n0639980001\n# 2 Ferris Bulot\n0639980002\n+33639980003\n";

    #[test]
    fn the_book_reads_back_in_order_and_survives_damage() {
        let book = parse(BOOK);
        assert_eq!(to_text(&book), BOOK);
        let damaged = format!("0639980009\n# 9 Zoé\nx\n{BOOK}# Sans couleur\n");
        let names = |book: &[Contact]| {
            let names = book.iter().map(|contact| contact.name.clone());
            names.collect::<Vec<_>>()
        };
        let read = parse(&damaged);
        assert_eq!(
            names(&read),
            ["Émile Quai", "Ferris Bulot", "Sans couleur", "Zoé"]
        );
        assert_eq!(read.last().map(|contact| contact.color), Some(1));
    }

    #[test]
    fn finds_who_writes() {
        let book = parse(BOOK);
        let name = |number| of(&book, number).map(|contact| contact.name.as_str());
        assert_eq!(name("+33639980001"), Some("Émile Quai"));
        assert_eq!(name("0639980003"), Some("Ferris Bulot"));
        assert_eq!(name("36105"), None);
        assert_eq!(next_color(&book), 0);
    }
}

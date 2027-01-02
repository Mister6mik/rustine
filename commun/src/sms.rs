//! Ce qui tient dans un SMS.
//!
//! Un SMS porte 160 lettres d'un petit alphabet, ou 70 lettres quelconques. Un texte plus long
//! part en plusieurs morceaux, un peu plus courts, que l'autre téléphone recolle.

/// L'alphabet des SMS, dans l'ordre de ses numéros (norme 3GPP 23.038). L'échappement, au
/// numéro 27, n'est pas une lettre.
const ALPHABET: &str = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞ\u{1b}ÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?\
¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";
/// Ceux qui s'écrivent avec un échappement, et prennent deux places.
const ESCAPED: [(char, u8); 9] = [
    ('^', 0x14),
    ('{', 0x28),
    ('}', 0x29),
    ('\\', 0x2f),
    ('[', 0x3c),
    ('~', 0x3d),
    (']', 0x3e),
    ('|', 0x40),
    ('€', 0x65),
];
const ESCAPE: u8 = 27;

/// Morceaux au plus dans un envoi : au-delà, mieux vaut plusieurs messages.
pub const MOST_PARTS: usize = 6;

/// Un texte prêt à partir, morceau par morceau.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parts {
    /// Dans le petit alphabet.
    Small(Vec<Vec<u8>>),
    /// En UTF-16.
    Wide(Vec<Vec<u16>>),
}

/// La place que prend un texte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    /// Combien de SMS.
    pub parts: usize,
    /// Places prises dans le dernier, et places qu'il offre.
    pub used: usize,
    /// Places offertes par un SMS de cet envoi.
    pub room: usize,
}

fn letter(c: char) -> Option<Vec<u8>> {
    if let Some((_, code)) = ESCAPED.iter().find(|(wanted, _)| *wanted == c) {
        return Some(vec![ESCAPE, *code]);
    }
    let at = ALPHABET.chars().position(|known| known == c)?;
    (c != '\u{1b}').then(|| u8::try_from(at).ok().map(|code| vec![code]))?
}

/// Range des lettres qui ne se coupent pas dans des morceaux d'une taille donnée.
fn pack<T>(letters: Vec<Vec<T>>, alone: usize, joined: usize) -> Vec<Vec<T>> {
    let total: usize = letters.iter().map(Vec::len).sum();
    let room = if total <= alone { alone } else { joined };
    let mut parts = vec![Vec::new()];
    for letter in letters {
        if parts
            .last()
            .is_some_and(|part| part.len() + letter.len() > room)
        {
            parts.push(Vec::new());
        }
        if let Some(part) = parts.last_mut() {
            part.extend(letter);
        }
    }
    parts
}

/// Découpe un texte.
#[must_use]
pub fn split(text: &str) -> Parts {
    let small: Option<Vec<_>> = text.chars().map(letter).collect();
    if let Some(small) = small {
        return Parts::Small(pack(small, 160, 153));
    }
    let wide = text.chars().map(|c| c.encode_utf16(&mut [0; 2]).to_vec());
    Parts::Wide(pack(wide.collect(), 70, 67))
}

/// Compte ce que prendra un texte.
#[must_use]
pub fn count(text: &str) -> Count {
    fn of<T>(parts: &[Vec<T>], alone: usize, joined: usize) -> Count {
        Count {
            parts: parts.len(),
            used: parts.last().map_or(0, Vec::len),
            room: if parts.len() > 1 { joined } else { alone },
        }
    }
    match split(text) {
        Parts::Small(parts) => of(&parts, 160, 153),
        Parts::Wide(parts) => of(&parts, 70, 67),
    }
}

/// Relit un texte du petit alphabet. Un numéro inconnu devient un espace.
#[must_use]
pub fn read_small(codes: &[u8]) -> String {
    let mut text = String::with_capacity(codes.len());
    let mut escaped = false;
    for code in codes {
        if std::mem::take(&mut escaped) {
            let found = ESCAPED.iter().find(|(_, known)| known == code);
            text.push(found.map_or(' ', |(c, _)| *c));
        } else if *code == ESCAPE {
            escaped = true;
        } else {
            let found = ALPHABET.chars().nth(usize::from(*code));
            text.push(found.unwrap_or(' '));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alphabet_has_its_places() {
        assert_eq!(ALPHABET.chars().count(), 128);
        for (c, code) in [('@', 0), ('É', 31), ('A', 65), ('a', 97), ('à', 127)] {
            assert_eq!(letter(c), Some(vec![code]));
        }
        assert_eq!(letter('€'), Some(vec![27, 0x65]));
        assert_eq!(letter('ê'), None);
        assert_eq!(letter('\u{1b}'), None);
    }

    #[test]
    fn counts_like_a_phone() {
        let count = |text: &str| {
            let count = count(text);
            (count.parts, count.used, count.room)
        };
        assert_eq!(count(""), (1, 0, 160));
        assert_eq!(count("J'arrive à 15 h."), (1, 16, 160));
        assert_eq!(count(&"a".repeat(160)), (1, 160, 160));
        assert_eq!(count(&"a".repeat(161)), (2, 8, 153));
        assert_eq!(count(&"€".repeat(81)), (2, 10, 153));
        assert_eq!(count("fête"), (1, 4, 70));
        // Un visage prend deux places, et ne se coupe pas.
        assert_eq!(count(&"😀".repeat(36)), (2, 6, 67));
    }

    #[test]
    fn small_letters_read_back() {
        let text = "Prix : 3 € [déjà payé]\nÀ";
        assert!(matches!(split(text), Parts::Wide(_)));
        let text = "Prix : 3 € [déjà payé]\nà";
        let Parts::Small(parts) = split(text) else {
            panic!("il tient dans le petit alphabet");
        };
        assert_eq!(read_small(&parts.concat()), text);
        assert_eq!(read_small(&[27, 1, 200]), "  ");
    }
}

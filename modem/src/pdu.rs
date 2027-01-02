//! Les SMS tels qu'ils voyagent, en octets écrits en hexadécimal (norme 3GPP 23.040).

use commun::{
    days_since_1970,
    sms::{self, Parts},
};

/// Un morceau de SMS prêt à partir.
#[derive(Debug, PartialEq, Eq)]
pub struct Outgoing {
    /// Sa longueur en octets, sans le centre de messages.
    pub length: usize,
    /// En hexadécimal.
    pub hex: String,
}

/// La place d'un morceau dans un message long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// Le même pour tous les morceaux d'un message.
    pub message: u16,
    /// Combien de morceaux.
    pub total: u8,
    /// Lequel, à partir de 1.
    pub rank: u8,
}

/// Un morceau de SMS reçu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    /// Numéro ou nom de qui l'envoie.
    pub sender: String,
    /// Quand son réseau l'a reçu, en secondes depuis 1970.
    pub at: i64,
    /// Ce qu'il dit. `None` si ce n'est pas du texte.
    pub text: Option<String>,
    /// S'il fait partie d'un message long.
    pub place: Option<Place>,
    /// Un signal du réseau, à ne pas montrer.
    pub silent: bool,
}

/// Découpe et écrit un SMS. `reference` distingue les messages longs entre eux.
pub fn write(number: &str, text: &str, reference: u8) -> Vec<Outgoing> {
    let (wide, parts): (bool, Vec<(usize, Vec<u8>)>) = match sms::split(text) {
        Parts::Small(parts) => {
            let several = parts.len() > 1;
            // L'en-tête prend sept places, dont un bit pour finir sur une frontière de lettre.
            let shift = usize::from(several);
            let parts = parts.iter().map(|part| {
                let places = part.len() + if several { 7 } else { 0 };
                (places, squeeze(part, shift))
            });
            (false, parts.collect())
        }
        Parts::Wide(parts) => {
            let header = if parts.len() > 1 { 6 } else { 0 };
            let parts = parts.iter().map(|part| {
                let bytes: Vec<u8> = part.iter().flat_map(|unit| unit.to_be_bytes()).collect();
                (bytes.len() + header, bytes)
            });
            (true, parts.collect())
        }
    };
    let total = parts.len();
    let digits = number.strip_prefix('+').unwrap_or(number);
    let mut pieces = Vec::new();
    for (at, (length, data)) in parts.into_iter().enumerate() {
        // Le premier octet laisse la puce choisir le centre de messages de la carte.
        let mut bytes = vec![0, if total > 1 { 0x41 } else { 0x01 }, 0];
        bytes.push(low(digits.len()));
        bytes.push(if number.starts_with('+') { 0x91 } else { 0x81 });
        bytes.extend(swapped(digits));
        bytes.extend([0, if wide { 8 } else { 0 }, low(length)]);
        if total > 1 {
            bytes.extend([5, 0, 3, reference, low(total), low(at + 1)]);
        }
        bytes.extend(data);
        pieces.push(Outgoing {
            length: bytes.len() - 1,
            hex: hex(&bytes),
        });
    }
    pieces
}

/// Une longueur qui tient toujours dans un octet : un SMS n'en a que 140.
fn low(length: usize) -> u8 {
    u8::try_from(length).unwrap_or(u8::MAX)
}

/// Les chiffres deux par deux, à l'envers, finis par F s'ils sont impairs.
fn swapped(digits: &str) -> Vec<u8> {
    let digits: Vec<u8> = digits.bytes().map(|b| b.wrapping_sub(b'0') & 15).collect();
    digits
        .chunks(2)
        .map(|pair| pair.first().unwrap_or(&0) | pair.get(1).unwrap_or(&15) << 4)
        .collect()
}

/// Serre des lettres de 7 bits dans des octets, après `shift` bits vides.
fn squeeze(codes: &[u8], shift: usize) -> Vec<u8> {
    let mut bytes = vec![0; (codes.len() * 7 + shift).div_ceil(8)];
    for (at, code) in codes.iter().enumerate() {
        for bit in 0..7 {
            let place = at * 7 + bit + shift;
            if code >> bit & 1 == 1
                && let Some(byte) = bytes.get_mut(place / 8)
            {
                *byte |= 1 << (place % 8);
            }
        }
    }
    bytes
}

/// L'inverse de [`squeeze`], sans lire hors des octets.
fn spread(bytes: &[u8], shift: usize, letters: usize) -> Vec<u8> {
    let bit = |place: usize| bytes.get(place / 8).map(|byte| byte >> (place % 8) & 1);
    let letter =
        |at: usize| (0..7).try_fold(0, |code, i| Some(code | bit(at * 7 + i + shift)? << i));
    (0..letters).map_while(letter).collect()
}

/// Lit des octets un à un, sans jamais dépasser.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    let digit = |half: u8| char::from_digit(u32::from(half), 16).unwrap_or('0');
    let halves = bytes.iter().flat_map(|byte| [byte >> 4, byte & 15]);
    halves
        .map(|half| digit(half).to_ascii_uppercase())
        .collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) || text.len() > 1024 {
        return None;
    }
    let digit = |b: u8| {
        char::from(b)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    text.as_bytes()
        .chunks(2)
        .map(|pair| Some(digit(*pair.first()?)? << 4 | digit(*pair.get(1)?)?))
        .collect()
}

/// Lit un SMS reçu. `None` s'il est abîmé ou d'une autre sorte.
pub fn read(hex: &str) -> Option<Incoming> {
    let bytes = unhex(hex)?;
    let mut reader = Reader(&bytes);
    let center = reader.byte()?;
    reader.take(usize::from(center))?;
    let kind = reader.byte()?;
    if kind & 3 != 0 {
        return None;
    }
    let sender = address(&mut reader)?;
    let protocol = reader.byte()?;
    let coding = reader.byte()?;
    let at = date(reader.take(7)?)?;
    let length = usize::from(reader.byte()?);
    let data = reader.0;
    let has_header = kind & 0x40 != 0;
    let header = if has_header {
        usize::from(*data.first()?) + 1
    } else {
        0
    };
    let (place, binary) = about(data.get(1..header).unwrap_or_default());
    let text = match coding {
        // Compressé, ou pour une appli : ce n'est pas du texte à lire.
        _ if binary || coding & 0xE0 == 0x20 || coding & 0xE0 == 0x60 => None,
        c if c & 0x80 == 0 && c & 0x0C == 0 || matches!(c >> 4, 0xC | 0xD) || c & 0xF4 == 0xF0 => {
            let skipped = (header * 8).div_ceil(7);
            let letters = length.checked_sub(skipped)?;
            let shift = skipped * 7 - header * 8;
            Some(sms::read_small(&spread(
                data.get(header..)?,
                shift,
                letters,
            )))
        }
        c if c & 0x8C == 0x08 || c >> 4 == 0xE => {
            let data = data.get(header..length.min(data.len()))?;
            let units = data
                .as_chunks()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair));
            Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
        }
        _ => None,
    };
    Some(Incoming {
        sender,
        at,
        text,
        place,
        silent: protocol == 0x40,
    })
}

/// Lit l'en-tête d'un morceau : sa place, et s'il s'adresse à une appli.
fn about(header: &[u8]) -> (Option<Place>, bool) {
    let mut reader = Reader(header);
    let (mut place, mut binary) = (None, false);
    while let Some((kind, length)) = reader.byte().zip(reader.byte()) {
        let Some(element) = reader.take(usize::from(length)) else {
            break;
        };
        let (message, total, rank) = match (kind, element) {
            (0, [message, total, rank]) => (u16::from(*message), *total, *rank),
            (8, [high, low, total, rank]) => (u16::from_be_bytes([*high, *low]), *total, *rank),
            (4 | 5, _) => {
                binary = true;
                continue;
            }
            _ => continue,
        };
        if total > 1 && (1..=total).contains(&rank) {
            place = Some(Place {
                message,
                total,
                rank,
            });
        }
    }
    (place, binary)
}

fn address(reader: &mut Reader<'_>) -> Option<String> {
    let digits = usize::from(reader.byte()?);
    let kind = reader.byte()?;
    let bytes = reader.take(digits.div_ceil(2))?;
    if kind & 0x70 == 0x50 {
        let name = sms::read_small(&spread(bytes, 0, digits * 4 / 7));
        let name = name.replace(char::is_control, " ").trim().to_owned();
        return Some(name);
    }
    let mut number = String::from(if kind & 0x70 == 0x10 { "+" } else { "" });
    let halves = bytes.iter().flat_map(|byte| [byte & 15, byte >> 4]);
    for digit in halves.take(digits).filter(|digit| *digit < 10) {
        number.push(char::from(b'0' + digit));
    }
    Some(number)
}

/// Lit une date : sept nombres à l'envers, le dernier étant le décalage en quarts d'heure.
fn date(bytes: &[u8]) -> Option<i64> {
    let number = |byte: u8| i64::from(byte & 15) * 10 + i64::from(byte >> 4);
    let [year, month, day, hour, minute, second, zone] = *bytes else {
        return None;
    };
    let shift = number(zone & !8) * 15 * 60;
    let shift = if zone & 8 == 0 { shift } else { -shift };
    let (month, day) = (number(month), number(day));
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_since_1970(2000 + number(year), month, day);
    Some(days * 86400 + number(hour) * 3600 + number(minute) * 60 + number(second) - shift)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Un SMS reçu, fabriqué à partir d'un SMS écrit.
    pub fn received(number: &str, text: &str, reference: u8) -> Vec<String> {
        write(number, text, reference)
            .iter()
            .map(|piece| {
                let bytes = unhex(&piece.hex).unwrap_or_default();
                let digits = number.trim_start_matches('+').len();
                let end = 5 + digits.div_ceil(2);
                let mut made = vec![0, bytes.get(1).copied().unwrap_or(0) & 0x40];
                made.extend(bytes.get(3..end + 2).unwrap_or_default());
                // Le 2 janvier 2027 à 16:08:10, une heure avant Londres.
                made.extend([0x72, 0x10, 0x20, 0x61, 0x80, 0x01, 0x40]);
                made.extend(bytes.get(end + 2..).unwrap_or_default());
                hex(&made)
            })
            .collect()
    }

    #[test]
    fn writes_the_textbook_message() {
        // L'exemple que donnent tous les cours sur les SMS.
        let sent = write("+46708251358", "hellohello", 0);
        let hex = "0001000B916407281553F800000AE8329BFD4697D9EC37";
        let expected = Outgoing {
            length: 22,
            hex: hex.to_owned(),
        };
        assert_eq!(sent, [expected]);
    }

    #[test]
    fn reads_the_textbook_message() {
        let hex = "07917283010010F5040BC87238880900F10000993092516195800AE8329BFD4697D9EC37";
        let read = read(hex);
        let read = read.map(|sms| (sms.sender, sms.at, sms.text));
        // Le 29 mars 1999 (ici 2099) à 15:16:59, deux heures après Londres.
        let text = Some("hellohello".to_owned());
        assert_eq!(read, Some(("27838890001".to_owned(), 4_078_473_419, text)));
    }

    #[test]
    fn long_messages_keep_every_letter() {
        for text in [
            "Rendez-vous à l'atelier, 12 € la chambre à air [ou 2 pour 20 €]. ".repeat(5),
            "Une fête, peut-être 😀 ? ".repeat(8),
        ] {
            let pieces = received("0639984127", &text, 7);
            assert!(pieces.len() > 1);
            let mut whole = String::new();
            for (at, piece) in pieces.iter().enumerate() {
                let Some(sms) = read(piece) else {
                    panic!("le morceau {at} se lit");
                };
                assert_eq!(sms.sender, "0639984127");
                assert_eq!(sms.at, 1_798_902_490);
                let place = sms.place.map(|p| (p.message, usize::from(p.total), p.rank));
                assert_eq!(place, Some((7, pieces.len(), low(at + 1))));
                whole.push_str(&sms.text.unwrap_or_default());
            }
            assert_eq!(whole, text);
        }
    }

    #[test]
    fn reads_names_and_hides_what_is_not_text() {
        // « Banque », en lettres.
        let name = "00040CD0C2B03B5E2F0300007210206180014002E834";
        let read_name = read(name).map(|sms| (sms.sender, sms.text));
        assert_eq!(read_name, Some(("Banque".into(), Some("hi".into()))));
        // Une annonce de MMS, adressée à une appli.
        let push = "0044048163980004721020618001400906050B8423F0000102";
        assert_eq!(read(push).map(|sms| sms.text), Some(None));
        let silent = "0004048163984000721020618001400169";
        assert_eq!(read(silent).map(|sms| sms.silent), Some(true));
    }

    #[test]
    fn damage_never_panics() {
        let whole = received("+33639984127", &"é".repeat(200), 1);
        let whole = whole.first().map_or("", String::as_str);
        for end in 0..whole.len() {
            let _ = read(whole.get(..end).unwrap_or_default());
        }
        for at in 0..whole.len() {
            for digit in ["0", "7", "F"] {
                let mut broken = whole.to_owned();
                broken.replace_range(at..=at, digit);
                let _ = read(&broken);
            }
        }
        assert_eq!(read("é"), None);
    }
}

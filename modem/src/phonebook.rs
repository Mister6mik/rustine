//! Les contacts gardés par la carte SIM : des noms courts, avec un seul numéro chacun.

use std::{
    io::{self, Read, Write},
    os::fd::AsFd,
    time::Duration,
};

use commun::contacts::{Contact, LONGEST_NAME, MOST_NUMBERS};
use commun::messages::dialled;

use crate::{
    at::{Line, Reply},
    pdu::{self, unhex},
};

const ANSWER: Duration = Duration::from_secs(5);
/// Une carte lente donne cinquante contacts en quelques secondes.
const READING: Duration = Duration::from_secs(20);
/// Places lues à la fois.
const STEP: u32 = 50;
/// Aucune carte n'en a autant.
const PLACES: u32 = 1000;
/// Pas de contact à ces places.
const NOT_FOUND: u32 = 22;

/// Lit les contacts de la carte, sans rien y changer.
///
/// # Errors
///
/// Si la puce ne parle plus.
pub fn read<T: Read + Write + AsFd>(line: &mut Line<T>) -> io::Result<Option<Vec<Contact>>> {
    let before = line.attempt("AT+CSCS?", ANSWER)?;
    // Sans cet alphabet, les noms perdraient leurs accents.
    let wide = matches!(line.attempt("AT+CSCS=\"UCS2\"", ANSWER)?, Reply::Done(_));
    let found = all(line, wide);
    if wide {
        let before = first(&before, "+CSCS:").map(|name| name.trim_matches('"').to_owned());
        let before = before.filter(|name| name != "UCS2");
        let before = before.as_deref().unwrap_or("IRA");
        // Certaines puces attendent déjà le nom dans l'alphabet qu'on quitte.
        let wide: Vec<u8> = before.bytes().flat_map(|byte| [0, byte]).collect();
        let hex = pdu::hex(&wide);
        for name in [before, &hex] {
            if let Reply::Done(_) = line.attempt(&format!("AT+CSCS=\"{name}\""), ANSWER)? {
                break;
            }
        }
    }
    found
}

fn first<'a>(reply: &'a Reply, prefix: &str) -> Option<&'a str> {
    let Reply::Done(lines) = reply else {
        return None;
    };
    let found = lines.iter().find_map(|line| line.strip_prefix(prefix));
    found.map(str::trim)
}

fn all<T: Read + Write + AsFd>(line: &mut Line<T>, wide: bool) -> io::Result<Option<Vec<Contact>>> {
    if let Reply::Refused(_) = line.attempt("AT+CPBS=\"SM\"", ANSWER)? {
        return Ok(None);
    }
    let size = line.attempt("AT+CPBR=?", ANSWER)?;
    let Some((low, high)) = first(&size, "+CPBR:").and_then(range) else {
        return Ok(None);
    };
    let high = high.min(low.saturating_add(PLACES - 1));
    let mut contacts: Vec<Contact> = Vec::new();
    for start in (low..=high).step_by(STEP as usize) {
        let end = high.min(start + STEP - 1);
        let lines = match line.attempt(&format!("AT+CPBR={start},{end}"), READING)? {
            Reply::Done(lines) => lines,
            Reply::Refused(Some(NOT_FOUND)) => continue,
            Reply::Refused(_) => return Ok(None),
        };
        for (name, number) in lines.iter().filter_map(|line| entry(line, wide)) {
            // Une personne à deux numéros y est deux fois.
            let same =
                |known: &&mut Contact| known.name == name && known.numbers.len() < MOST_NUMBERS;
            if let Some(known) = contacts.iter_mut().find(same) {
                known.numbers.push(number);
            } else {
                contacts.push(Contact {
                    name,
                    color: 0,
                    numbers: vec![number],
                });
            }
        }
    }
    Ok(Some(contacts))
}

/// Les places de la carte, dans `(1-250),40,16`.
fn range(text: &str) -> Option<(u32, u32)> {
    let (places, _) = text.strip_prefix('(')?.split_once(')')?;
    let (low, high) = places.split_once('-')?;
    Some((low.trim().parse().ok()?, high.trim().parse().ok()?))
}

/// Un nom et un numéro, dans `+CPBR: 3,"0639980110",129,"Camille"`.
fn entry(line: &str, wide: bool) -> Option<(String, String)> {
    let (_, rest) = line.strip_prefix("+CPBR:")?.split_once('"')?;
    let (number, rest) = rest.split_once('"')?;
    let (kind, rest) = rest.trim_start_matches(',').split_once(',')?;
    let (_, name) = rest.split_once('"')?;
    let (name, _) = name.rsplit_once('"')?;
    let spread = |text: &str| wide.then(|| utf16(text)).flatten();
    // Le numéro reste en chiffres sur la plupart des puces.
    let digits = spread(number).and_then(|number| dialled(&number));
    let mut number = digits.or_else(|| dialled(number))?;
    if kind.trim() == "145" && !number.starts_with('+') {
        number.insert(0, '+');
    }
    let name = spread(name).unwrap_or_else(|| name.to_owned());
    let name = name.replace(|c: char| c.is_control() || c == '\u{ffff}', " ");
    let name: String = name.trim().chars().take(LONGEST_NAME).collect();
    let name = if name.is_empty() {
        number.clone()
    } else {
        name
    };
    Some((name, number))
}

fn utf16(hex: &str) -> Option<String> {
    let bytes = unhex(hex)?;
    let (pairs, rest) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
    rest.is_empty().then(|| String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::at::tests::chip;

    #[test]
    fn reads_the_card_and_leaves_the_alphabet_as_it_was() -> io::Result<()> {
        let mut line = chip(&[
            ("AT+CSCS?", "\r\n+CSCS: \"GSM\"\r\n\r\nOK\r\n"),
            ("AT+CSCS=\"UCS2\"", "\r\nOK\r\n"),
            ("AT+CPBS=\"SM\"", "\r\nOK\r\n"),
            ("AT+CPBR=?", "\r\n+CPBR: (1-120),40,16\r\n\r\nOK\r\n"),
            (
                "AT+CPBR=1,50",
                "\r\n+CPBR: 1,\"0639980110\",129,\"005A006F00E9\"\r\n+CPBR: 2,\"33639980111\",145,\"005A006F00E9\"\r\n+CPBR: 3,\"*123#\",129,\"0041\"\r\n\r\nOK\r\n",
            ),
            ("AT+CPBR=51,100", "\r\n+CME ERROR: 22\r\n"),
            (
                "AT+CPBR=101,120",
                "\r\n+CPBR: 101,\"00330036003100300035\",129,\"\"\r\n\r\nOK\r\n",
            ),
            ("AT+CSCS=\"GSM\"", "\r\nERROR\r\n"),
            ("AT+CSCS=\"00470053004D\"", "\r\nOK\r\n"),
        ])?;
        let contact = |name: &str, numbers: &[&str]| Contact {
            name: name.to_owned(),
            color: 0,
            numbers: numbers.iter().map(|&number| number.to_owned()).collect(),
        };
        let expected = vec![
            contact("Zoé", &["0639980110", "+33639980111"]),
            contact("36105", &["36105"]),
        ];
        assert_eq!(read(&mut line)?, Some(expected));
        Ok(())
    }

    #[test]
    fn says_when_the_card_refuses() -> io::Result<()> {
        let mut line = chip(&[
            ("AT+CSCS?", "\r\nERROR\r\n"),
            ("AT+CSCS=\"UCS2\"", "\r\nERROR\r\n"),
            ("AT+CPBS=\"SM\"", "\r\n+CME ERROR: 14\r\n"),
        ])?;
        assert_eq!(read(&mut line)?, None);
        assert_eq!(
            entry("+CPBR: 1,\"0639980110\",129,\"Lou \"la\" CAFE\"", false),
            Some(("Lou \"la\" CAFE".to_owned(), "0639980110".to_owned()))
        );
        assert_eq!(entry("+CPBR: 1,\"06", true), None);
        Ok(())
    }
}

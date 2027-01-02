//! Parle à la puce réveillée, avec les commandes `AT` des vieux modems.

use std::{
    io::{self, Read, Write},
    os::fd::AsFd,
    time::{Duration, Instant},
};

use commun::modem::Card;
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
};

/// Une réponse plus longue n'en est pas une.
const LONGEST: usize = 16 << 10;
/// Ce qu'on garde du nom de version.
const VERSION: usize = 60;

/// Une réponse.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// Acceptée, avec ses lignes.
    Done(Vec<String>),
    /// Refusée, avec le numéro de l'erreur s'il y en a un.
    Refused(Option<u32>),
}

/// La ligne de commande de la puce.
#[derive(Debug)]
pub struct Line<T>(pub T);

impl<T: Read + Write + AsFd> Line<T> {
    /// Envoie une commande et attend sa réponse.
    pub fn ask(&mut self, command: &str, patience: Duration) -> io::Result<Reply> {
        let end = Instant::now() + patience;
        self.0.write_all(format!("{command}\r").as_bytes())?;
        let mut received = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let wait = PollTimeout::try_from(left + Duration::from_millis(1));
            let mut watched = [PollFd::new(self.0.as_fd(), PollFlags::POLLIN)];
            match poll(&mut watched, wait.unwrap_or(PollTimeout::from(1000_u16))) {
                Ok(0) | Err(Errno::EINTR) => continue,
                Ok(_) => {}
                Err(e) => return Err(e.into()),
            }
            let mut piece = [0; 4096];
            let length = self.0.read(&mut piece)?;
            if length == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            received.extend(piece.get(..length).unwrap_or_default());
            if let Some(reply) = parse(&received, command) {
                return Ok(reply);
            }
            if received.len() > LONGEST {
                return Err(io::Error::other("réponse trop longue"));
            }
        }
    }

    /// Ce que la puce dit de la carte SIM. `None` si elle la lit encore.
    pub fn card(&mut self, patience: Duration) -> io::Result<Option<Card>> {
        Ok(match self.ask("AT+CPIN?", patience)? {
            Reply::Done(lines) => lines.iter().find_map(|line| {
                let state = line.strip_prefix("+CPIN:")?.trim();
                Some(match state {
                    "READY" => Card::Ready,
                    "SIM PIN" => Card::Pin,
                    "SIM PUK" => Card::Puk,
                    _ => Card::Broken,
                })
            }),
            Reply::Refused(Some(10)) => Some(Card::Absent),
            Reply::Refused(Some(11)) => Some(Card::Pin),
            Reply::Refused(Some(12)) => Some(Card::Puk),
            Reply::Refused(Some(13 | 15)) => Some(Card::Broken),
            Reply::Refused(_) => None,
        })
    }

    /// La version du programme de la puce, qui est la même sur tous les téléphones du modèle.
    pub fn version(&mut self, patience: Duration) -> io::Result<Option<String>> {
        let Reply::Done(lines) = self.ask("AT+CGMR", patience)? else {
            return Ok(None);
        };
        let line = lines.first().map(|line| {
            let line = line.strip_prefix("+CGMR:").unwrap_or(line);
            let graphic = line.trim().chars().filter(|c| matches!(c, ' '..='~'));
            puces::report::hide_numbers(&graphic.take(VERSION).collect::<String>())
        });
        Ok(line.filter(|line| !line.is_empty()))
    }
}

/// Relit ce qui est arrivé. `None` tant que la réponse n'est pas finie.
fn parse(received: &[u8], command: &str) -> Option<Reply> {
    let text = String::from_utf8_lossy(received);
    let mut lines = Vec::new();
    // La dernière ligne est encore en train d'arriver.
    let (whole, _) = text.rsplit_once('\n')?;
    for line in whole.lines().map(str::trim) {
        if line == "OK" {
            return Some(Reply::Done(lines));
        }
        if line == "ERROR" {
            return Some(Reply::Refused(None));
        }
        let error = line
            .strip_prefix("+CME ERROR:")
            .or_else(|| line.strip_prefix("+CMS ERROR:"));
        if let Some(number) = error {
            return Some(Reply::Refused(number.trim().parse().ok()));
        }
        // La puce répète la commande tant qu'on ne lui dit pas de se taire.
        if !line.is_empty() && line != command {
            lines.push(line.to_owned());
        }
    }
    None
}

#[cfg(test)]
pub mod tests {
    use std::{os::unix::net::UnixStream, thread};

    use super::*;

    const SHORT: Duration = Duration::from_millis(500);

    /// Une fausse puce, qui répond dans l'ordre à ces commandes puis raccroche.
    pub fn chip(script: &'static [(&str, &str)]) -> io::Result<Line<UnixStream>> {
        let (ours, mut chip) = UnixStream::pair()?;
        thread::spawn(move || {
            for (command, reply) in script {
                let mut received = vec![0; command.len() + 1];
                let read = chip.read_exact(&mut received);
                if read.is_err() || received != format!("{command}\r").as_bytes() {
                    return;
                }
                // En deux fois : une réponse peut arriver coupée.
                let (start, end) = reply.split_at(reply.len() / 2);
                let _ = chip.write_all(start.as_bytes());
                thread::sleep(Duration::from_millis(5));
                let _ = chip.write_all(end.as_bytes());
            }
        });
        Ok(Line(ours))
    }

    #[test]
    fn reads_every_card_state() -> io::Result<()> {
        let mut line = chip(&[
            ("AT+CPIN?", "AT+CPIN?\r\r\n+CPIN: READY\r\n\r\nOK\r\n"),
            (
                "AT+CPIN?",
                "\r\n+CREG: 0\r\n\r\n+CPIN: SIM PIN\r\n\r\nOK\r\n",
            ),
            ("AT+CPIN?", "\r\n+CPIN: SIM PUK\r\n\r\nOK\r\n"),
            ("AT+CPIN?", "\r\n+CPIN: PH-NET PIN\r\n\r\nOK\r\n"),
            ("AT+CPIN?", "\r\n+CME ERROR: 10\r\n"),
            ("AT+CPIN?", "\r\n+CME ERROR: 14\r\n"),
            ("AT+CPIN?", "\r\nERROR\r\n"),
        ])?;
        for expected in [
            Some(Card::Ready),
            Some(Card::Pin),
            Some(Card::Puk),
            Some(Card::Broken),
            Some(Card::Absent),
            None,
            None,
        ] {
            assert_eq!(line.card(SHORT)?, expected);
        }
        // La puce a raccroché.
        assert!(line.card(SHORT).is_err());
        Ok(())
    }

    #[test]
    fn a_version_hides_long_numbers() -> io::Result<()> {
        let mut line = chip(&[
            (
                "AT+CGMR",
                "\r\n+CGMR: MOLY.LR12A.R3.V94 490154203237518\r\n\r\nOK\r\n",
            ),
            ("AT+CGMR", "\r\nOK\r\n"),
        ])?;
        let version = Some("MOLY.LR12A.R3.V94 xxxxxxxxxxxxxxx".to_owned());
        assert_eq!(line.version(SHORT)?, version);
        assert_eq!(line.version(SHORT)?, None);
        Ok(())
    }

    #[test]
    fn a_silent_chip_does_not_block() -> io::Result<()> {
        let (ours, _chip) = UnixStream::pair()?;
        let error = Line(ours).ask("AT", Duration::from_millis(30)).err();
        assert_eq!(error.map(|e| e.kind()), Some(io::ErrorKind::TimedOut));
        Ok(())
    }
}

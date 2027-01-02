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

use crate::pdu::Outgoing;

/// L'invite arrive tout de suite, ou jamais.
const PROMPT: Duration = Duration::from_secs(10);
/// Une réponse plus longue n'en est pas une.
/// La plus longue est la liste de tous les SMS gardés par la puce.
const LONGEST: usize = 128 << 10;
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
pub struct Line<T> {
    /// Le port du noyau.
    pub port: T,
    /// Vrai si la puce a annoncé un SMS : elle le dit quand elle veut, même au milieu d'une
    /// réponse.
    pub mail: bool,
}

/// Ce qu'on attend de la puce.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    /// La fin d'une réponse.
    End,
    /// L'invite à écrire un SMS, ou un refus.
    Prompt,
}

/// Fin d'un SMS, et abandon.
const SEND: char = '\u{1a}';
const ESCAPE: &[u8] = b"\x1b";

impl<T: Read + Write + AsFd> Line<T> {
    /// Une ligne neuve.
    pub const fn new(port: T) -> Self {
        Self { port, mail: false }
    }

    /// Envoie une commande et attend sa réponse.
    pub fn ask(&mut self, command: &str, patience: Duration) -> io::Result<Reply> {
        self.hush()?;
        self.port.write_all(format!("{command}\r").as_bytes())?;
        self.receive(command, patience, Wanted::End)
    }

    /// Comme [`Line::ask`], mais une puce muette compte comme un refus.
    pub fn attempt(&mut self, command: &str, patience: Duration) -> io::Result<Reply> {
        self.ask(command, patience).or_else(|e| match e.kind() {
            io::ErrorKind::TimedOut => Ok(Reply::Refused(None)),
            _ => Err(e),
        })
    }

    /// Envoie un SMS déjà mis en octets. Vrai si le réseau l'a pris.
    pub fn send(&mut self, sms: &Outgoing, patience: Duration) -> io::Result<Reply> {
        self.hush()?;
        let command = format!("AT+CMGS={}", sms.length);
        self.port.write_all(format!("{command}\r").as_bytes())?;
        match self.receive(&command, PROMPT, Wanted::Prompt) {
            Ok(Reply::Done(_)) => {}
            Ok(refused) => return Ok(refused),
            Err(e) => {
                // Sans cela, la puce prendrait la commande suivante pour un SMS.
                self.port.write_all(ESCAPE)?;
                return Err(e);
            }
        }
        self.port
            .write_all(format!("{}{SEND}", sms.hex).as_bytes())?;
        self.receive(&command, patience, Wanted::End)
    }

    /// Lit ce que la puce a dit sans qu'on lui demande rien.
    pub fn hush(&mut self) -> io::Result<()> {
        let mut heard = Vec::new();
        while self.wait(Duration::ZERO)? && heard.len() < LONGEST {
            self.read(&mut heard)?;
        }
        self.listen(&heard);
        Ok(())
    }

    fn listen(&mut self, heard: &[u8]) {
        self.mail |= heard.windows(6).any(|word| word == b"+CMTI:");
    }

    /// Vrai si la puce a dit quelque chose à temps.
    fn wait(&self, patience: Duration) -> io::Result<bool> {
        let patience = PollTimeout::try_from(patience).unwrap_or(PollTimeout::from(1000_u16));
        let mut watched = [PollFd::new(self.port.as_fd(), PollFlags::POLLIN)];
        match poll(&mut watched, patience) {
            Ok(ready) => Ok(ready > 0),
            Err(Errno::EINTR) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn read(&mut self, received: &mut Vec<u8>) -> io::Result<()> {
        let mut piece = [0; 4096];
        let length = self.port.read(&mut piece)?;
        if length == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        received.extend(piece.get(..length).unwrap_or_default());
        Ok(())
    }

    fn receive(&mut self, command: &str, patience: Duration, wanted: Wanted) -> io::Result<Reply> {
        let end = Instant::now() + patience;
        let mut received = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.listen(&received);
                return Err(io::ErrorKind::TimedOut.into());
            }
            if !self.wait(left + Duration::from_millis(1))? {
                continue;
            }
            self.read(&mut received)?;
            // L'invite n'a pas de fin de ligne.
            let prompt = received.trim_ascii_end().ends_with(b"\n>");
            if wanted == Wanted::Prompt && prompt {
                self.listen(&received);
                return Ok(Reply::Done(Vec::new()));
            }
            if let Some(reply) = parse(&received, command) {
                self.listen(&received);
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
        Ok(Line::new(ours))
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
    fn sends_a_message_after_the_prompt() -> io::Result<()> {
        let sms = Outgoing {
            length: 3,
            hex: "00AABBCC".to_owned(),
        };
        let mut line = chip(&[
            ("AT+CMGS=3", "\r\n> "),
            // Le SMS finit par son signe de fin, puis l'essai attend un retour : la commande
            // suivante le donne.
            ("00AABBCC\u{1a}AT", "\r\n+CMGS: 4\r\n\r\nOK\r\n"),
        ])?;
        let sent = line.send(&sms, Duration::from_millis(50));
        assert_eq!(sent.err().map(|e| e.kind()), Some(io::ErrorKind::TimedOut));
        assert_eq!(line.ask("AT", SHORT)?, Reply::Done(vec!["+CMGS: 4".into()]));
        let mut line = chip(&[("AT+CMGS=3", "\r\n+CMS ERROR: 500\r\n")])?;
        assert_eq!(line.send(&sms, SHORT)?, Reply::Refused(Some(500)));
        Ok(())
    }

    #[test]
    fn hears_a_new_message_at_any_time() -> io::Result<()> {
        let mut line = chip(&[("AT", "\r\n+CMTI: \"ME\",3\r\n\r\nOK\r\n")])?;
        line.ask("AT", SHORT)?;
        assert!(line.mail);
        let (ours, mut chip) = UnixStream::pair()?;
        let mut line = Line::new(ours);
        line.hush()?;
        assert!(!line.mail);
        // Une réponse en retard ne compte pas pour la commande suivante.
        chip.write_all(b"\r\n+CMTI: \"ME\",3\r\n\r\nOK\r\n")?;
        line.hush()?;
        assert!(line.mail);
        let late = line.ask("AT", Duration::from_millis(30));
        assert!(late.is_err());
        Ok(())
    }

    #[test]
    fn a_silent_chip_does_not_block() -> io::Result<()> {
        let (ours, _chip) = UnixStream::pair()?;
        let error = Line::new(ours).ask("AT", Duration::from_millis(30)).err();
        assert_eq!(error.map(|e| e.kind()), Some(io::ErrorKind::TimedOut));
        Ok(())
    }
}

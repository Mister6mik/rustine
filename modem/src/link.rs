//! Ce que se disent le service, qui garde les messages, et le programme qui parle à la puce.
//!
//! Une demande ou une nouvelle par ligne, dans deux tuyaux. Fermer le premier endort la puce.

use std::{
    io::{self, Read},
    os::fd::{AsFd, BorrowedFd},
    time::Duration,
};

use commun::{
    messages::{fold, unfold},
    modem::Order,
};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
};

/// Une ligne plus longue est abîmée.
const LONGEST: usize = 256 << 10;

/// Ce que le service demande.
#[derive(Debug, PartialEq, Eq)]
pub enum Demand {
    /// Donner un code à la carte.
    Code(Order),
    /// Envoyer un SMS.
    Send {
        /// Le numéro du message gardé.
        id: u32,
        /// À qui.
        number: String,
        /// Ce qu'il dit.
        text: String,
    },
    /// Le message reçu est à l'abri : la puce peut l'oublier.
    Kept,
    /// Lire les contacts de la carte SIM, pour cette demande de l'appli.
    Copy(u32),
}

impl Demand {
    /// La ligne à écrire.
    pub fn to_line(&self) -> String {
        match self {
            Self::Code(order) => format!("{}\n", order.to_text()),
            Self::Send { id, number, text } => {
                format!("envoyer\t{id}\t{number}\t{}\n", fold(text))
            }
            Self::Kept => "garde\n".to_owned(),
            Self::Copy(id) => format!("carte\t{id}\n"),
        }
    }

    fn parse(line: &str) -> Option<Self> {
        if line == "garde" {
            return Some(Self::Kept);
        }
        if let Some(rest) = line.strip_prefix("envoyer\t") {
            let mut words = rest.splitn(3, '\t');
            return Some(Self::Send {
                id: words.next()?.parse().ok()?,
                number: words.next()?.to_owned(),
                text: unfold(words.next()?),
            });
        }
        if let Some(id) = line.strip_prefix("carte\t") {
            return Some(Self::Copy(id.parse().ok()?));
        }
        Order::parse(line).map(Self::Code)
    }
}

/// Ce que raconte le programme qui parle à la puce.
#[derive(Debug, PartialEq, Eq)]
pub enum News {
    /// Un SMS est arrivé.
    Received {
        /// Quand.
        at: i64,
        /// De qui.
        number: String,
        /// Ce qu'il dit.
        text: String,
    },
    /// Ce message est parti.
    Sent(u32),
    /// Celui-ci n'est pas parti.
    Failed(u32),
    /// Les contacts de la carte SIM en toutes lettres, ou rien si elle n'a pas pu être lue.
    Copied(u32, Option<String>),
}

impl News {
    /// La ligne à écrire.
    pub fn to_line(&self) -> String {
        match self {
            Self::Received { at, number, text } => {
                format!("recu\t{at}\t{number}\t{}\n", fold(text))
            }
            Self::Sent(id) => format!("parti\t{id}\n"),
            Self::Failed(id) => format!("rate\t{id}\n"),
            Self::Copied(id, None) => format!("carte\t{id}\n"),
            Self::Copied(id, Some(contacts)) => format!("carte\t{id}\t{}\n", fold(contacts)),
        }
    }

    /// Relit une ligne.
    pub fn parse(line: &str) -> Option<Self> {
        let (name, rest) = line.split_once('\t')?;
        Some(match name {
            "recu" => {
                let mut words = rest.splitn(3, '\t');
                Self::Received {
                    at: words.next()?.parse().ok()?,
                    number: words.next()?.to_owned(),
                    text: unfold(words.next()?),
                }
            }
            "parti" => Self::Sent(rest.parse().ok()?),
            "rate" => Self::Failed(rest.parse().ok()?),
            "carte" => match rest.split_once('\t') {
                Some((id, contacts)) => Self::Copied(id.parse().ok()?, Some(unfold(contacts))),
                None => Self::Copied(rest.parse().ok()?, None),
            },
            _ => return None,
        })
    }
}

/// Un tuyau lu ligne par ligne, sans jamais attendre plus que prévu.
#[derive(Debug)]
pub struct Lines<T> {
    port: T,
    waiting: Vec<u8>,
}

/// Ce qui met fin à une attente.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// Une ligne.
    Line(String),
    /// L'autre bout est fermé.
    Closed,
    /// L'autre port a quelque chose à dire.
    Other,
    /// Rien.
    Nothing,
}

impl<T: Read + AsFd> Lines<T> {
    /// Un tuyau neuf.
    pub const fn new(port: T) -> Self {
        Self {
            port,
            waiting: Vec::new(),
        }
    }

    /// Le tuyau, pour l'attendre avec d'autres.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.port.as_fd()
    }

    fn line(&mut self) -> Option<Event> {
        let end = self.waiting.iter().position(|byte| *byte == b'\n')?;
        let rest = self.waiting.split_off(end + 1);
        let line = std::mem::replace(&mut self.waiting, rest);
        let line = String::from_utf8_lossy(&line).trim_end().to_owned();
        Some(Event::Line(line))
    }

    /// Attend une ligne, ou un signe de l'autre port.
    pub fn next(&mut self, wait: Duration, other: Option<BorrowedFd<'_>>) -> io::Result<Event> {
        if let Some(line) = self.line() {
            return Ok(line);
        }
        let wait = PollTimeout::try_from(wait).unwrap_or(PollTimeout::from(1000_u16));
        let mut watched = vec![PollFd::new(self.port.as_fd(), PollFlags::POLLIN)];
        watched.extend(other.map(|other| PollFd::new(other, PollFlags::POLLIN)));
        match poll(&mut watched, wait) {
            Ok(0) | Err(Errno::EINTR) => return Ok(Event::Nothing),
            Ok(_) => {}
            Err(e) => return Err(e.into()),
        }
        let ours = watched.first().and_then(PollFd::any) == Some(true);
        drop(watched);
        if !ours {
            return Ok(Event::Other);
        }
        let mut piece = [0; 4096];
        let length = self.port.read(&mut piece)?;
        if length == 0 {
            return Ok(Event::Closed);
        }
        self.waiting.extend(piece.get(..length).unwrap_or_default());
        if self.waiting.len() > LONGEST {
            self.waiting.clear();
        }
        Ok(self.line().unwrap_or(Event::Nothing))
    }
}

/// Une demande du service, s'il en a fait une.
pub fn demand(line: &str) -> Option<Demand> {
    Demand::parse(line)
}

#[cfg(test)]
mod tests {
    use std::{io::Write, os::unix::net::UnixStream};

    use commun::modem::Code;

    use super::*;

    #[test]
    fn lines_survive_a_round_trip() {
        for demand in [
            Demand::Kept,
            Demand::Copy(3),
            Demand::Code(Order::Pin(Code("1234".to_owned()))),
            Demand::Send {
                id: 7,
                number: "0639984127".to_owned(),
                text: "Deux\nlignes".to_owned(),
            },
        ] {
            let line = demand.to_line();
            assert_eq!(Demand::parse(line.trim_end_matches('\n')), Some(demand));
        }
        for news in [
            News::Sent(1),
            News::Failed(2),
            News::Copied(3, None),
            News::Copied(4, Some(String::new())),
            News::Copied(5, Some("# 0 Lou\n36105\n".to_owned())),
            News::Received {
                at: 5,
                number: String::new(),
                text: "Deux\nlignes".to_owned(),
            },
        ] {
            let line = news.to_line();
            assert_eq!(News::parse(line.trim_end_matches('\n')), Some(news));
        }
    }

    #[test]
    fn a_pipe_gives_whole_lines() -> io::Result<()> {
        const SHORT: Duration = Duration::from_millis(20);
        let (ours, mut service) = UnixStream::pair()?;
        let (chip, mut speaker) = UnixStream::pair()?;
        let mut lines = Lines::new(ours);
        service.write_all(b"une\ndeu")?;
        assert_eq!(lines.next(SHORT, None)?, Event::Line("une".to_owned()));
        assert_eq!(lines.next(SHORT, None)?, Event::Nothing);
        speaker.write_all(b"!")?;
        assert_eq!(lines.next(SHORT, Some(chip.as_fd()))?, Event::Other);
        service.write_all(b"x\n")?;
        assert_eq!(lines.next(SHORT, None)?, Event::Line("deux".to_owned()));
        drop(service);
        assert_eq!(lines.next(SHORT, None)?, Event::Closed);
        Ok(())
    }
}

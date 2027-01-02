//! Les SMS gardés par le téléphone, et ce que l'appli Messages demande au service.
//!
//! Le service du réseau mobile est le seul à écrire les messages. L'appli les lit, et lui
//! envoie ses demandes par une prise que seul son groupe peut ouvrir.

use std::{
    fs, io,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
};

use crate::sms;

/// Dossier des messages. Seul le groupe de l'appli le lit.
pub const FOLDER: &str = "/data/messages";
/// Dossier de la prise et de l'état du réseau, effacé à chaque démarrage.
pub const LIVE: &str = "/run/messages";
/// Groupe de l'appli Messages.
pub const GROUP: u32 = 9003;
/// Messages gardés, au plus. Les plus anciens partent d'abord.
pub const MOST: usize = 5000;

/// Le fichier des messages.
#[must_use]
pub fn path() -> PathBuf {
    Path::new(FOLDER).join("messages.txt")
}

/// Une copie de l'état du réseau mobile, que l'appli peut lire.
#[must_use]
pub fn state_path() -> PathBuf {
    Path::new(LIVE).join("etat")
}

/// La prise du service.
#[must_use]
pub fn orders_path() -> PathBuf {
    Path::new(LIVE).join("demandes")
}

/// Où en est un message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Reçu, pas encore lu.
    New,
    /// Reçu et lu.
    Read,
    /// Écrit, et qui partira dès que possible.
    Waiting,
    /// En train de partir.
    Sending,
    /// Parti.
    Sent,
    /// Refusé, ou coupé en chemin.
    Failed,
}

const STATUSES: [(Status, &str); 6] = [
    (Status::New, "nouveau"),
    (Status::Read, "lu"),
    (Status::Waiting, "attend"),
    (Status::Sending, "part"),
    (Status::Sent, "parti"),
    (Status::Failed, "rate"),
];

/// Un message, reçu ou écrit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Son numéro, différent de celui de tous les autres messages gardés.
    pub id: u32,
    /// Où il en est.
    pub status: Status,
    /// Quand il a été écrit, en secondes depuis 1970.
    pub at: i64,
    /// Le numéro de l'autre personne, ou un nom comme ceux qu'emploient les services.
    pub number: String,
    /// Ce qu'il dit.
    pub text: String,
}

impl Message {
    /// Vrai s'il vient de quelqu'un d'autre.
    #[must_use]
    pub fn is_received(&self) -> bool {
        matches!(self.status, Status::New | Status::Read)
    }

    fn parse(line: &str) -> Option<Self> {
        let mut words = line.splitn(5, '\t');
        let id = words.next()?.parse().ok()?;
        let status = words.next()?;
        Some(Self {
            id,
            status: STATUSES.iter().find(|(_, name)| *name == status)?.0,
            at: words.next()?.parse().ok()?,
            number: words.next()?.to_owned(),
            text: unfold(words.next()?),
        })
    }

    fn to_line(&self) -> String {
        let known = STATUSES.iter().find(|(status, _)| *status == self.status);
        let status = known.map_or("", |(_, name)| name);
        let Self { id, at, .. } = self;
        let number = self.number.replace(char::is_control, " ");
        format!("{id}\t{status}\t{at}\t{number}\t{}\n", fold(&self.text))
    }
}

/// Un texte sur une seule ligne.
#[must_use]
pub fn fold(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => line.push_str("\\\\"),
            '\n' => line.push_str("\\n"),
            c if c.is_control() => {}
            c => line.push(c),
        }
    }
    line
}

/// Le texte d'une ligne écrite par [`fold`].
#[must_use]
pub fn unfold(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut letters = line.chars();
    while let Some(c) = letters.next() {
        text.push(match c {
            '\\' if letters.next() == Some('n') => '\n',
            // L'autre échappement est celui de la barre elle-même, déjà avalée.
            c => c,
        });
    }
    text
}

/// Relit les messages. Une ligne abîmée est ignorée.
#[must_use]
pub fn parse(text: &str) -> Vec<Message> {
    text.lines().filter_map(Message::parse).collect()
}

/// Un message par ligne.
#[must_use]
pub fn to_text(messages: &[Message]) -> String {
    messages.iter().map(Message::to_line).collect()
}

/// Relit les messages gardés.
///
/// # Errors
///
/// Si le fichier est illisible. Absent, il ne contient rien.
pub fn read(path: &Path) -> io::Result<Vec<Message>> {
    match fs::read(path) {
        Ok(bytes) => Ok(parse(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Un numéro tel qu'on le compose, sans espaces. `None` si ce n'en est pas un.
#[must_use]
pub fn dialled(text: &str) -> Option<String> {
    let number: String = text
        .chars()
        .filter(|c| !matches!(c, ' ' | '.' | '-' | '(' | ')' | '\u{a0}'))
        .collect();
    let digits = number.strip_prefix('+').unwrap_or(&number);
    let valid = (3..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    valid.then_some(number)
}

/// Une même personne s'écrit `+33 6…`, `0033 6…` ou `06…` : sa forme française, si elle en a
/// une.
#[must_use]
pub fn national(number: &str) -> String {
    let number = dialled(number).unwrap_or_else(|| number.trim().to_owned());
    for prefix in ["+33", "0033"] {
        if let Some(rest) = number.strip_prefix(prefix)
            && rest.len() == 9
        {
            return format!("0{rest}");
        }
    }
    number
}

/// Le texte avec ce que la police de Rustine sait écrire : elle n'a pas les petits dessins, et
/// une bulle vide ne dirait rien. Les plus courants deviennent leur forme en lettres.
#[must_use]
pub fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut last = "";
    for c in text.chars() {
        let word = match c {
            // Teintes, liens et variantes accompagnent un dessin, sans rien montrer.
            '\u{200b}'..='\u{200f}'
            | '\u{2060}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{1f3fb}'..='\u{1f3ff}' => continue,
            '\u{2764}' | '\u{2665}' | '\u{1f493}'..='\u{1f49f}' => "<3",
            '\u{1f44d}' | '\u{1f44c}' => "(ok)",
            '\u{1f602}' | '\u{1f923}' => "(rire)",
            '\u{1f618}' | '\u{1f617}' | '\u{1f619}' | '\u{1f61a}' | '\u{1f48b}' => ":*",
            '\u{1f609}' => ";)",
            '\u{1f600}'..='\u{1f60f}' | '\u{1f642}' | '\u{263a}' => ":)",
            '\u{1f61e}'..='\u{1f62d}' | '\u{1f641}' | '\u{2639}' => ":(",
            '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}' => "(dessin)",
            _ => "",
        };
        if word.is_empty() {
            plain.push(c);
        } else if word != last {
            // Un dessin collé à un mot s'en détache.
            if !plain.is_empty() && !plain.ends_with(char::is_whitespace) {
                plain.push(' ');
            }
            plain.push_str(word);
        }
        last = word;
    }
    plain
}

/// Un numéro facile à lire : `06 39 98 41 27`.
#[must_use]
pub fn readable(number: &str) -> String {
    let number = national(number);
    if number.len() != 10 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return number;
    }
    let mut shown = String::with_capacity(14);
    for (at, digit) in number.chars().enumerate() {
        if at > 0 && at % 2 == 0 {
            shown.push(' ');
        }
        shown.push(digit);
    }
    shown
}

/// Ce que l'appli Messages demande au service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Écrire à ce numéro.
    Send(String, String),
    /// Essayer encore.
    Retry(u32),
    /// Effacer un message.
    Erase(u32),
    /// Effacer toute une conversation.
    Forget(String),
    /// La conversation avec ce numéro est lue.
    Seen(String),
}

impl Order {
    fn to_text(&self) -> String {
        match self {
            Self::Send(number, text) => format!("ecrire\t{number}\t{}", fold(text)),
            Self::Retry(id) => format!("encore\t{id}"),
            Self::Erase(id) => format!("effacer\t{id}"),
            Self::Forget(number) => format!("oublier\t{number}"),
            Self::Seen(number) => format!("lu\t{number}"),
        }
    }

    /// Relit une demande. `None` si elle est mal formée : l'appli n'est pas sûre.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (name, rest) = text.split_once('\t')?;
        Some(match name {
            "ecrire" => {
                let (number, text) = rest.split_once('\t')?;
                let (number, text) = (dialled(number)?, unfold(text));
                let parts = sms::count(&text).parts;
                if text.trim().is_empty() || parts > sms::MOST_PARTS {
                    return None;
                }
                Self::Send(number, text)
            }
            "encore" => Self::Retry(rest.parse().ok()?),
            "effacer" => Self::Erase(rest.parse().ok()?),
            "oublier" => Self::Forget(rest.to_owned()),
            "lu" => Self::Seen(rest.to_owned()),
            _ => return None,
        })
    }

    /// Envoie la demande au service.
    ///
    /// # Errors
    ///
    /// Si le service ne tourne pas ou ne suit plus.
    pub fn send(&self) -> io::Result<()> {
        let socket = UnixDatagram::unbound()?;
        socket.set_nonblocking(true)?;
        socket.send_to(self.to_text().as_bytes(), orders_path())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_pictures_become_words() {
        let text = "C'est prêt\u{1f44d}\u{1f3fd} \u{2764}\u{fe0f}\u{2764}\u{fe0f} \u{1f4e6}";
        assert_eq!(plain(text), "C'est prêt (ok) <3 (dessin)");
        assert_eq!(plain("\u{1f602}"), "(rire)");
        assert_eq!(plain("L'été « 3 € »…"), "L'été « 3 € »…");
    }

    #[test]
    fn messages_survive_a_round_trip_and_damage() {
        let message = |id, status, text: &str| Message {
            id,
            status,
            at: 1_798_914_670,
            number: "0639984127".to_owned(),
            text: text.to_owned(),
        };
        let messages = [
            message(1, Status::New, "Deux\nlignes \\n et\tle reste"),
            message(2, Status::Failed, ""),
        ];
        let text = to_text(&messages);
        assert_eq!(text.lines().count(), 2);
        let read = parse(&format!("abîmé\n{text}3\tinconnu\t0\t1\tx\n"));
        assert_eq!(read.len(), 2);
        let first = read.first().map(|message| message.text.as_str());
        assert_eq!(first, Some("Deux\nlignes \\n etle reste"));
        assert_eq!(read.get(1), messages.get(1));
    }

    #[test]
    fn a_person_has_one_number() {
        for number in ["+33639984127", "06 39 98 41 27", "0033639984127"] {
            assert_eq!(national(number), "0639984127");
            assert_eq!(readable(number), "06 39 98 41 27");
        }
        assert_eq!(national("36105"), "36105");
        assert_eq!(readable("Banque"), "Banque");
        assert_eq!(readable("+441632960123"), "+441632960123");
        for wrong in ["", "12", "06a", "+", "1234567890123456"] {
            assert_eq!(dialled(wrong), None);
        }
    }

    #[test]
    fn orders_survive_a_round_trip_and_refuse_nonsense() {
        for order in [
            Order::Send("0639984127".into(), "À 15 h\tou\n16 h ?".into()),
            Order::Retry(3),
            Order::Erase(4),
            Order::Forget("Banque".into()),
            Order::Seen("0639984127".into()),
        ] {
            let read = Order::parse(&order.to_text());
            if let Order::Send(number, _) = order {
                let text = "À 15 hou\n16 h ?".to_owned();
                assert_eq!(read, Some(Order::Send(number, text)));
            } else {
                assert_eq!(read, Some(order));
            }
        }
        let long = format!("ecrire\t0639984127\t{}", "a".repeat(2000));
        for wrong in [
            "",
            "ecrire\t06",
            "ecrire\tAT+\tx",
            "ecrire\t0639984127\t ",
            &long,
        ] {
            assert_eq!(Order::parse(wrong), None);
        }
    }
}

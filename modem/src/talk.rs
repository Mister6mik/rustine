//! Une puce réveillée : sa carte SIM, son réseau et ses SMS.

use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    os::fd::AsFd,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use commun::{
    contacts,
    modem::{Card, Check, Network, Order, State},
};

use crate::{
    at::{Line, Reply},
    link::{Demand, Event, Lines, News, demand},
    operators,
    pdu::{self, Incoming},
    phonebook,
    report::say,
};

const ANSWER: Duration = Duration::from_secs(5);
/// Allumer la carte SIM, ou l'antenne, prend parfois du temps.
const POWER: Duration = Duration::from_secs(20);
/// Une carte qui hésite plus longtemps est dite illisible.
const CARD: Duration = Duration::from_secs(40);
/// Le temps que met un réseau encombré à prendre un SMS.
const SENDING: Duration = Duration::from_secs(70);
/// Le temps que met le service à écrire un message dans la mémoire.
const KEEPING: Duration = Duration::from_secs(10);
/// Un message long incomplet depuis un jour ne le sera jamais.
const INCOMPLETE: i64 = 24 * 3600;

/// Le programme qui parle à la puce.
#[derive(Debug)]
pub struct Talk<'a, T, P, W> {
    /// La puce.
    pub line: Line<T>,
    /// Les demandes du service.
    pub demands: Lines<P>,
    /// Ce qu'on lui raconte.
    pub news: W,
    /// L'état à publier.
    pub state: &'a mut State,
    waiting: VecDeque<Demand>,
    antenna: bool,
    registration: String,
    reference: u8,
}

/// Le résultat d'une commande, sans ce qu'elle a répondu.
fn outcome(reply: &Reply) -> String {
    match reply {
        Reply::Done(_) => "OK".to_owned(),
        Reply::Refused(Some(number)) => format!("erreur {number}"),
        Reply::Refused(None) => "erreur".to_owned(),
    }
}

/// Les nombres après un préfixe, comme `+CREG: 0,1`.
fn numbers(reply: &Reply, prefix: &str) -> Vec<Option<i32>> {
    let Reply::Done(lines) = reply else {
        return Vec::new();
    };
    let found = lines.iter().find_map(|line| line.strip_prefix(prefix));
    let Some(line) = found else {
        return Vec::new();
    };
    let words = line.split(',').map(|word| word.trim().trim_matches('"'));
    words.map(|word| word.parse().ok()).collect()
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.ok()
        .and_then(|t| t.as_secs().try_into().ok())
        .unwrap_or(0)
}

impl<'a, T: Read + Write + AsFd, P: Read + AsFd, W: Write> Talk<'a, T, P, W> {
    /// Une conversation qui commence.
    pub fn new(line: Line<T>, demands: Lines<P>, news: W, state: &'a mut State) -> Self {
        let clock = u64::try_from(now()).unwrap_or(0) % 256;
        Self {
            line,
            demands,
            news,
            state,
            waiting: VecDeque::new(),
            antenna: false,
            registration: String::new(),
            reference: u8::try_from(clock).unwrap_or(0),
        }
    }

    /// Premiers mots avec la puce : sa version, puis la carte SIM allumée mais l'antenne éteinte.
    pub fn greet(&mut self) -> io::Result<()> {
        let end = Instant::now() + Duration::from_secs(20);
        while let Err(e) = self.line.ask("AT", Duration::from_secs(2)) {
            if e.kind() != io::ErrorKind::TimedOut || Instant::now() > end {
                say(&format!("AT : {e}"));
                return Err(io::Error::other("La puce a démarré mais ne répond pas."));
            }
        }
        say("la puce répond");
        for command in ["ATE0", "AT+CMEE=1"] {
            self.tell(command, ANSWER)?;
        }
        self.state.version = self.line.version(ANSWER)?;
        let version = self.state.version.as_deref().unwrap_or("?");
        say(&format!("version : {version}"));
        // Sans cela, la carte ne répondra pas, et la page le dira.
        self.tell("AT+CFUN=4", POWER).map(drop)
    }

    /// Envoie une commande et raconte son résultat.
    fn tell(&mut self, command: &str, patience: Duration) -> io::Result<Reply> {
        let reply = self.line.attempt(command, patience)?;
        say(&format!("{command} : {}", outcome(&reply)));
        Ok(reply)
    }

    /// Garde l'état, et le publie.
    fn publish(&self) {
        if let Err(e) = self.state.publish() {
            say(&format!("état : {e}"));
        }
    }

    /// Veille sur la puce, jusqu'à ce qu'on demande de l'endormir.
    pub fn watch(&mut self, mut alive: impl FnMut() -> io::Result<()>) -> io::Result<()> {
        let mut doubt = Instant::now() + CARD;
        loop {
            alive()?;
            match self.line.card(ANSWER) {
                Ok(Some(card)) => {
                    doubt = Instant::now() + CARD;
                    self.card(card)?;
                }
                // Elle la relit, par exemple en allumant l'antenne.
                Ok(None) if Instant::now() < doubt => {}
                Ok(None) => self.card(Card::Broken)?,
                // Une réponse en retard sera ignorée au tour suivant.
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {}
                Err(e) => return Err(e),
            }
            let open = if self.state.card == Card::Ready {
                if !self.antenna {
                    self.connect()?;
                }
                self.network()?;
                self.line.mail = false;
                self.mail()?
            } else {
                true
            };
            if !open || !self.pause()? {
                return Ok(());
            }
        }
    }

    /// Endort la carte et l'antenne. La puce range ses réglages avant de s'arrêter.
    pub fn goodbye(&mut self) {
        say("la puce s'endort");
        let _ = self.line.ask("AT+CFUN=0", ANSWER);
    }

    fn card(&mut self, card: Card) -> io::Result<()> {
        if card == self.state.card {
            return Ok(());
        }
        say(&format!("carte SIM : {card:?}"));
        self.state.card = card;
        // Une erreur de code PIN ne dit rien du code PUK.
        self.state.check = Check::None;
        if card != Card::Ready {
            self.state.network = None;
        }
        self.tries()?;
        self.publish();
        Ok(())
    }

    /// Demande combien d'essais il reste pour le code attendu.
    fn tries(&mut self) -> io::Result<()> {
        let place = match self.state.card {
            Card::Pin => 0,
            Card::Puk => 2,
            _ => {
                self.state.tries = None;
                return Ok(());
            }
        };
        let reply = self.line.attempt("AT+EPINC", ANSWER)?;
        let left = numbers(&reply, "+EPINC:").get(place).copied().flatten();
        self.state.tries = left.and_then(|left| left.try_into().ok());
        Ok(())
    }

    /// Attend une demande, un signe de la puce, ou le prochain tour. Faux s'il faut l'endormir.
    fn pause(&mut self) -> io::Result<bool> {
        let pause = match (self.state.card, &self.state.network) {
            (Card::Unknown, _) => 1,
            (Card::Ready, Some(_)) => 30,
            _ => 5,
        };
        let end = Instant::now() + Duration::from_secs(pause);
        loop {
            if let Some(demand) = self.waiting.pop_front() {
                self.obey(demand)?;
                return Ok(true);
            }
            let left = end.saturating_duration_since(Instant::now());
            match self.demands.next(left, Some(self.line.port.as_fd()))? {
                Event::Closed => return Ok(false),
                Event::Line(line) => self.waiting.extend(demand(&line)),
                Event::Other => {
                    self.line.hush()?;
                    if self.line.mail {
                        return Ok(true);
                    }
                }
                Event::Nothing if Instant::now() >= end => return Ok(true),
                Event::Nothing => {}
            }
        }
    }

    fn obey(&mut self, demand: Demand) -> io::Result<()> {
        match demand {
            Demand::Code(order) => self.code(&order),
            Demand::Send { id, number, text } => {
                let sent = self.send(&number, &text)?;
                let news = if sent {
                    News::Sent(id)
                } else {
                    News::Failed(id)
                };
                self.news.write_all(news.to_line().as_bytes())
            }
            Demand::Copy(id) => {
                let found = if self.state.card == Card::Ready {
                    phonebook::read(&mut self.line)?
                } else {
                    None
                };
                let count = found.as_ref().map(Vec::len);
                say(&format!("contacts de la carte : {count:?}"));
                let text = found.map(|found| contacts::to_text(&found));
                let news = News::Copied(id, text);
                self.news.write_all(news.to_line().as_bytes())
            }
            // Arrivé trop tard : le message sera redonné, et reconnu.
            Demand::Kept => Ok(()),
        }
    }

    /// Donne un code à la carte, une seule fois : elle se bloque après trois erreurs.
    fn code(&mut self, order: &Order) -> io::Result<()> {
        let command = match (order, self.state.card) {
            (Order::Pin(pin), Card::Pin) => format!("AT+CPIN=\"{}\"", pin.0),
            (Order::Puk(puk, pin), Card::Puk) => format!("AT+CPIN=\"{}\",\"{}\"", puk.0, pin.0),
            _ => return Ok(()),
        };
        self.state.check = Check::Running;
        self.publish();
        let reply = self.line.attempt(&command, POWER)?;
        let accepted = matches!(reply, Reply::Done(_));
        say(&format!("code de la carte : {}", outcome(&reply)));
        self.state.check = if accepted {
            Check::None
        } else {
            Check::Refused
        };
        self.tries()?;
        self.publish();
        Ok(())
    }

    /// Allume l'antenne.
    fn connect(&mut self) -> io::Result<()> {
        self.antenna = true;
        self.tell("AT+CMGF=0", ANSWER)?;
        // Les SMS reçus attendent dans la puce que le service les ait gardés.
        self.tell("AT+CPMS=\"ME\",\"ME\",\"ME\"", ANSWER)?;
        if let Reply::Refused(_) = self.tell("AT+CNMI=2,1,0,0,0", ANSWER)? {
            self.tell("AT+CNMI=1,1,0,0,0", ANSWER)?;
        }
        self.tell("AT+EDALLOW=1", ANSWER)?;
        // Un réseau 4G veut connaître le point d'accès dès l'inscription.
        if let Reply::Done(lines) = self.line.attempt("AT+CIMI", ANSWER)? {
            let digits = lines
                .iter()
                .find(|l| l.len() > 5 && l.bytes().all(|b| b.is_ascii_digit()));
            let operator = digits.and_then(|d| operators::of(d.get(..5)?));
            say(&format!(
                "opérateur de la carte : {}",
                operator.map_or("?", |o| o.name)
            ));
            if let Some(operator) = operator {
                let (access, login, password) = operator.access;
                let kind = if login.is_empty() { 0 } else { 3 };
                let both = "\"IPV4V6\"";
                self.tell(
                    &format!(
                        "AT+EIAAPN=\"{access}\",0,{both},{both},{kind},\"{login}\",\"{password}\""
                    ),
                    ANSWER,
                )?;
                self.tell(&format!("AT+CGDCONT=1,{both},\"{access}\""), ANSWER)?;
            }
        }
        // 2G, 3G et 4G, en préférant la 4G.
        self.tell("AT+ERAT=6,4", ANSWER)?;
        self.tell("AT+CFUN=1", POWER)?;
        self.tell("AT+COPS=3,0", ANSWER).map(drop)
    }

    /// Regarde si le téléphone est inscrit sur un réseau.
    fn network(&mut self) -> io::Result<()> {
        let mut states = Vec::new();
        for name in ["CREG", "CGREG", "CEREG"] {
            let reply = self.line.attempt(&format!("AT+{name}?"), ANSWER)?;
            states.push(
                numbers(&reply, &format!("+{name}:"))
                    .get(1)
                    .copied()
                    .flatten(),
            );
        }
        // Chez soi ou en itinérance, et pour les SMS seulement.
        let found = states.iter().flatten().any(|s| matches!(s, 1 | 5 | 6 | 7));
        let registration = format!("{states:?}");
        if registration != self.registration {
            say(&format!("inscription sur le réseau : {registration}"));
            self.registration = registration;
        }
        let network = if found { Some(self.describe()?) } else { None };
        if network != self.state.network {
            if network.as_ref().map(|n| &n.name) != self.state.network.as_ref().map(|n| &n.name) {
                let name = network.as_ref().map_or("aucun", |n| n.name.as_str());
                say(&format!("réseau : {name}"));
            }
            self.state.network = network;
            self.publish();
        }
        Ok(())
    }

    fn describe(&mut self) -> io::Result<Network> {
        let reply = self.line.attempt("AT+COPS?", ANSWER)?;
        let access = numbers(&reply, "+COPS:").get(3).copied().flatten();
        let kind = match access {
            Some(0 | 1 | 3) => "2G",
            Some(2 | 4..=6) => "3G",
            Some(7..) => "4G",
            _ => "",
        };
        let mut name = None;
        if let Reply::Done(lines) = &reply {
            let line = lines.iter().find(|line| line.starts_with("+COPS:"));
            name = line.and_then(|line| line.split('"').nth(1));
        }
        let name = name.unwrap_or_default().replace(char::is_control, " ");
        let name = match operators::of(&name) {
            Some(operator) => operator.name.to_owned(),
            None => name.trim().chars().take(30).collect(),
        };
        Ok(Network {
            name,
            signal: self.signal()?,
            kind: kind.to_owned(),
        })
    }

    /// La force du signal, de 0 à 4.
    fn signal(&mut self) -> io::Result<u8> {
        let reply = self.line.attempt("AT+CSQ", ANSWER)?;
        if let Some(Some(level @ 0..=31)) = numbers(&reply, "+CSQ:").first().copied() {
            return Ok(match level {
                0..=2 => 0,
                3..=7 => 1,
                8..=12 => 2,
                13..=18 => 3,
                _ => 4,
            });
        }
        // En 4G, certaines puces ne remplissent que la réponse plus récente.
        let reply = self.line.attempt("AT+CESQ", ANSWER)?;
        let level = numbers(&reply, "+CESQ:").get(5).copied().flatten();
        Ok(match level {
            Some(56..=97) => 4,
            Some(41..=55) => 3,
            Some(31..=40) => 2,
            Some(21..=30) => 1,
            _ => 0,
        })
    }

    fn send(&mut self, number: &str, text: &str) -> io::Result<bool> {
        self.reference = self.reference.wrapping_add(1);
        for piece in pdu::write(number, text, self.reference) {
            let reply = match self.line.send(&piece, SENDING) {
                Ok(reply) => reply,
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                    say("envoi d'un SMS : pas de réponse");
                    return Ok(false);
                }
                Err(e) => return Err(e),
            };
            say(&format!("envoi d'un SMS : {}", outcome(&reply)));
            if !matches!(reply, Reply::Done(_)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Relève les SMS gardés par la puce. Faux s'il faut l'endormir.
    fn mail(&mut self) -> io::Result<bool> {
        let Reply::Done(lines) = self.line.attempt("AT+CMGL=4", POWER)? else {
            return Ok(true);
        };
        for (places, sms) in sort(&lines, now()) {
            if let Some(sms) = sms {
                let text = sms.text.unwrap_or_else(|| {
                    "Un message sans texte, sans doute une photo (MMS). Rustine ne sait pas l'ouvrir."
                        .to_owned()
                });
                let news = News::Received {
                    at: sms.at,
                    number: sms.sender,
                    text,
                };
                self.news.write_all(news.to_line().as_bytes())?;
                say("un SMS reçu");
                match self.kept()? {
                    Event::Closed => return Ok(false),
                    Event::Other => {}
                    _ => {
                        say("le service n'a pas gardé le SMS : la puce le garde");
                        return Ok(true);
                    }
                }
            }
            for place in places {
                self.line.attempt(&format!("AT+CMGD={place}"), ANSWER)?;
            }
        }
        Ok(true)
    }

    /// Attend que le service ait gardé le message, ce que dit [`Event::Other`].
    fn kept(&mut self) -> io::Result<Event> {
        let end = Instant::now() + KEEPING;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.demands.next(left, None)? {
                Event::Closed => return Ok(Event::Closed),
                Event::Line(line) => match demand(&line) {
                    Some(Demand::Kept) => return Ok(Event::Other),
                    other => self.waiting.extend(other),
                },
                _ if left.is_zero() => return Ok(Event::Nothing),
                _ => {}
            }
        }
    }
}

/// Range les SMS de la puce : les messages entiers, avec les places à vider ensuite. Un message
/// sans contenu est à effacer sans le montrer.
fn sort(lines: &[String], now: i64) -> Vec<(Vec<u32>, Option<Incoming>)> {
    let mut whole = Vec::new();
    let mut long: Vec<Vec<(u32, Incoming)>> = Vec::new();
    let mut lines = lines.iter();
    while let Some(line) = lines.next() {
        let Some(header) = line.strip_prefix("+CMGL:") else {
            continue;
        };
        let place = header
            .split(',')
            .next()
            .and_then(|at| at.trim().parse().ok());
        let Some((place, hex)) = place.zip(lines.next()) else {
            continue;
        };
        match pdu::read(hex) {
            None => {
                say("un SMS illisible, effacé");
                whole.push((vec![place], None));
            }
            Some(sms) if sms.silent => whole.push((vec![place], None)),
            Some(sms) if sms.place.is_some() => {
                let same = |piece: &(u32, Incoming)| {
                    let key = |sms: &Incoming| sms.place.map(|p| (p.message, p.total));
                    piece.1.sender == sms.sender && key(&piece.1) == key(&sms)
                };
                match long
                    .iter_mut()
                    .find(|group| group.first().is_some_and(same))
                {
                    Some(group) => group.push((place, sms)),
                    None => long.push(vec![(place, sms)]),
                }
            }
            Some(sms) => whole.push((vec![place], Some(sms))),
        }
    }
    whole.extend(long.into_iter().filter_map(|group| join(group, now)));
    whole.sort_by_key(|(_, sms)| sms.as_ref().map(|sms| sms.at));
    whole
}

/// Recolle un message long. `None` s'il faut attendre la suite.
fn join(mut pieces: Vec<(u32, Incoming)>, now: i64) -> Option<(Vec<u32>, Option<Incoming>)> {
    let rank = |sms: &Incoming| sms.place.map_or(0, |place| place.rank);
    pieces.sort_by_key(|(_, sms)| rank(sms));
    let (_, first) = pieces.first()?;
    let total = first.place?.total;
    let newest = pieces.iter().map(|(_, sms)| sms.at).max()?;
    let mut whole = Incoming {
        text: None,
        place: None,
        ..first.clone()
    };
    let mut text = String::new();
    let mut missing = false;
    for wanted in 1..=total {
        let found = pieces.iter().find(|(_, sms)| rank(sms) == wanted);
        missing |= found.is_none();
        let piece = found.map_or(Some("…"), |(_, sms)| sms.text.as_deref());
        text.push_str(piece.unwrap_or_default());
    }
    if missing && now - newest < INCOMPLETE {
        return None;
    }
    whole.at = newest;
    // Un MMS annoncé en deux morceaux n'a pas de texte non plus.
    whole.text = pieces
        .iter()
        .any(|(_, sms)| sms.text.is_some())
        .then_some(text);
    Some((
        pieces.iter().map(|(place, _)| *place).collect(),
        Some(whole),
    ))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use commun::modem::Code;

    use super::*;
    use crate::{at::tests::chip, pdu::tests::received};

    type Bench = (UnixStream, UnixStream);

    /// Deux tuyaux vers le service : ses demandes, et ce qu'il entend.
    fn pipes() -> io::Result<(Bench, Bench)> {
        let (demands, service) = UnixStream::pair()?;
        let (news, heard) = UnixStream::pair()?;
        heard.set_read_timeout(Some(ANSWER))?;
        Ok(((demands, news), (service, heard)))
    }

    #[test]
    fn a_chip_without_card_still_introduces_itself() -> io::Result<()> {
        let line = chip(&[
            ("AT", "AT\r\r\nOK\r\n"),
            ("ATE0", "ATE0\r\r\nOK\r\n"),
            ("AT+CMEE=1", "\r\nOK\r\n"),
            ("AT+CGMR", "\r\n+CGMR: MOLY.LR12A\r\n\r\nOK\r\n"),
            ("AT+CFUN=4", "\r\nOK\r\n"),
            ("AT+CPIN?", "\r\n+CME ERROR: 10\r\n"),
        ])?;
        let ((demands, news), _service) = pipes()?;
        let mut state = State::default();
        let mut talk = Talk::new(line, Lines::new(demands), news, &mut state);
        talk.greet()?;
        assert_eq!(talk.state.version.as_deref(), Some("MOLY.LR12A"));
        assert_eq!(talk.line.card(ANSWER)?, Some(Card::Absent));
        Ok(())
    }

    #[test]
    fn a_wrong_code_is_tried_once() -> io::Result<()> {
        let line = chip(&[
            ("AT+CPIN?", "\r\n+CPIN: SIM PIN\r\n\r\nOK\r\n"),
            ("AT+EPINC", "\r\n+EPINC: 3,3,10,10\r\n\r\nOK\r\n"),
            ("AT+CPIN=\"0000\"", "\r\n+CME ERROR: 16\r\n"),
            ("AT+EPINC", "\r\n+EPINC: 2,3,10,10\r\n\r\nOK\r\n"),
            ("AT+CPIN=\"1234\"", "\r\nOK\r\n"),
            ("AT+EPINC", "\r\n+EPINC: 3,3,10,10\r\n\r\nOK\r\n"),
        ])?;
        let ((demands, news), _service) = pipes()?;
        let mut state = State::default();
        let mut talk = Talk::new(line, Lines::new(demands), news, &mut state);
        let card = talk.line.card(ANSWER)?.unwrap_or_default();
        talk.card(card)?;
        assert_eq!(talk.state.tries, Some(3));
        let pin = |code: &str| Demand::Code(Order::Pin(Code(code.to_owned())));
        talk.obey(pin("0000"))?;
        assert_eq!(
            (talk.state.tries, talk.state.check),
            (Some(2), Check::Refused)
        );
        talk.obey(pin("1234"))?;
        assert_eq!((talk.state.tries, talk.state.check), (Some(3), Check::None));
        Ok(())
    }

    #[test]
    fn finds_a_network() -> io::Result<()> {
        let line = chip(&[
            ("AT+CREG?", "\r\n+CREG: 0,1\r\n\r\nOK\r\n"),
            ("AT+CGREG?", "\r\n+CGREG: 0,0\r\n\r\nOK\r\n"),
            ("AT+CEREG?", "\r\n+CEREG: 0,1\r\n\r\nOK\r\n"),
            (
                "AT+COPS?",
                "\r\n+COPS: 0,0,\"Mobile du quai\",7\r\n\r\nOK\r\n",
            ),
            ("AT+CSQ", "\r\n+CSQ: 99,99\r\n\r\nOK\r\n"),
            ("AT+CESQ", "\r\n+CESQ: 99,99,255,255,20,45\r\n\r\nOK\r\n"),
            ("AT+CREG?", "\r\n+CREG: 0,2\r\n\r\nOK\r\n"),
            ("AT+CGREG?", "\r\nERROR\r\n"),
            ("AT+CEREG?", "\r\n+CEREG: 0,3\r\n\r\nOK\r\n"),
        ])?;
        let ((demands, news), _service) = pipes()?;
        let mut state = State::default();
        let mut talk = Talk::new(line, Lines::new(demands), news, &mut state);
        talk.network()?;
        let network = Network {
            name: "Mobile du quai".to_owned(),
            signal: 3,
            kind: "4G".to_owned(),
        };
        assert_eq!(talk.state.network, Some(network));
        talk.network()?;
        assert_eq!(talk.state.network, None);
        Ok(())
    }

    #[test]
    fn a_message_is_forgotten_by_the_chip_once_kept() -> io::Result<()> {
        let line = chip(&[
            (
                "AT+CMGL=4",
                "\r\n+CMGL: 2,0,,22\r\n00000481973600007210206180014002E834\r\n\r\nOK\r\n",
            ),
            ("AT+CMGD=2", "\r\nOK\r\n"),
        ])?;
        let ((demands, news), (mut service, heard)) = pipes()?;
        let mut state = State::default();
        let mut talk = Talk::new(line, Lines::new(demands), news, &mut state);
        // Une demande arrivée entre-temps n'est pas perdue.
        service.write_all(b"pin 1234\ngarde\n")?;
        assert!(talk.mail()?);
        assert_eq!(talk.waiting.len(), 1);
        let mut heard = Lines::new(heard);
        let Event::Line(line) = heard.next(ANSWER, None)? else {
            panic!("le service entend le message");
        };
        let Some(News::Received { number, .. }) = News::parse(&line) else {
            panic!("c'est un message reçu");
        };
        assert_eq!(number, "7963");
        Ok(())
    }

    #[test]
    fn long_messages_wait_for_all_their_pieces() {
        let text = "Une fête sur le quai, avec du café. ".repeat(4);
        let pieces = received("0639984127", &text, 9);
        assert!(pieces.len() > 2);
        let listed = |kept: &[usize]| {
            let mut lines = Vec::new();
            for at in kept {
                lines.push(format!("+CMGL: {at},1,,30"));
                lines.extend(pieces.get(*at).cloned());
            }
            lines
        };
        let day = 1_798_902_490;
        let last = pieces.len() - 1;
        let mut all: Vec<usize> = (0..=last).rev().collect();
        let found = sort(&listed(&all), day);
        let found = found.first().map(|(places, sms)| {
            let text = sms.as_ref().and_then(|sms| sms.text.clone());
            (places.len(), text)
        });
        assert_eq!(found, Some((pieces.len(), Some(text))));
        all.pop();
        assert_eq!(sort(&listed(&all), day).len(), 0);
        // Le début n'arrivera plus.
        let late = sort(&listed(&all), day + 2 * INCOMPLETE);
        let late = late.first().and_then(|(_, sms)| sms.as_ref()?.text.clone());
        assert!(late.is_some_and(|text| text.starts_with('…')));
    }
}

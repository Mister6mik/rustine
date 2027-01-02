//! Ce que le service du réseau mobile dit de la puce, et les ordres qu'il accepte.
//!
//! Comme pour le Wi-Fi : l'état est un fichier, les ordres arrivent par une prise, et seul root
//! touche à l'un et à l'autre. Ni numéro, ni identifiant de carte ou d'appareil n'y passe.

use std::{
    fmt, fs, io,
    ops::RangeInclusive,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
};

/// Dossier du service, effacé à chaque démarrage.
pub const FOLDER: &str = "/run/modem";

/// Fichier où le service écrit son état.
#[must_use]
pub fn state_path() -> PathBuf {
    Path::new(FOLDER).join("etat")
}

/// Prise où le service attend les ordres.
#[must_use]
pub fn orders_path() -> PathBuf {
    Path::new(FOLDER).join("ordres")
}

/// Où en est la puce.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Endormie.
    #[default]
    Off,
    /// Elle démarre, et lit ses réglages.
    Starting,
    /// Elle répond.
    On,
}

const PHASES: [(Phase, &str); 3] = [
    (Phase::Off, "endormie"),
    (Phase::Starting, "demarrage"),
    (Phase::On, "reveillee"),
];

/// Ce que la puce dit de la carte SIM.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Card {
    /// Elle n'a encore rien dit.
    #[default]
    Unknown,
    /// Pas de carte dans le téléphone.
    Absent,
    /// Reconnue, sans code ou déjà déverrouillée.
    Ready,
    /// Elle attend son code PIN.
    Pin,
    /// Bloquée : elle attend son code PUK.
    Puk,
    /// Là, mais illisible.
    Broken,
}

const CARDS: [(Card, &str); 6] = [
    (Card::Unknown, "inconnue"),
    (Card::Absent, "absente"),
    (Card::Ready, "prete"),
    (Card::Pin, "pin"),
    (Card::Puk, "puk"),
    (Card::Broken, "illisible"),
];

fn name_of<T: PartialEq>(names: &[(T, &'static str)], wanted: &T) -> &'static str {
    names
        .iter()
        .find_map(|(value, name)| (value == wanted).then_some(*name))
        .unwrap_or_default()
}

fn value_of<T: Copy + Default>(names: &[(T, &str)], wanted: &str) -> T {
    names
        .iter()
        .find_map(|(value, name)| (*name == wanted).then_some(*value))
        .unwrap_or_default()
}

/// Le réseau mobile trouvé.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    /// Nom de l'opérateur.
    pub name: String,
    /// Force du signal, de 0 à 4.
    pub signal: u8,
    /// `4G`, `3G` ou `2G`. Vide si la puce ne le dit pas.
    pub kind: String,
}

/// Où en est le dernier code tapé.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Check {
    /// Rien à en dire.
    #[default]
    None,
    /// La carte l'examine.
    Running,
    /// La carte n'en a pas voulu.
    Refused,
}

const CHECKS: [(Check, &str); 3] = [
    (Check::None, ""),
    (Check::Running, "examen"),
    (Check::Refused, "refus"),
];

/// Un code de la carte SIM. Il ne s'affiche dans aucun journal.
#[derive(Clone, PartialEq, Eq)]
pub struct Code(pub String);

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(…)")
    }
}

impl Code {
    /// Vrai si la carte peut l'accepter : des chiffres seulement, et en nombre voulu.
    #[must_use]
    pub fn is_plausible(&self, lengths: RangeInclusive<usize>) -> bool {
        lengths.contains(&self.0.len()) && self.0.bytes().all(|b| b.is_ascii_digit())
    }
}

/// Longueurs d'un code PIN, et d'un code PUK.
pub const PIN: RangeInclusive<usize> = 4..=8;
/// Voir [`PIN`].
pub const PUK: RangeInclusive<usize> = 8..=8;

/// État de la puce mobile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Étape.
    pub phase: Phase,
    /// La carte SIM.
    pub card: Card,
    /// Essais restants pour le code que la carte attend.
    pub tries: Option<u8>,
    /// Le dernier code tapé.
    pub check: Check,
    /// Le réseau, s'il est trouvé.
    pub network: Option<Network>,
    /// Version du programme de la puce.
    pub version: Option<String>,
    /// Dernier problème, à montrer.
    pub problem: Option<String>,
}

impl State {
    /// Lit l'état publié. `None` si le service ne tourne pas.
    #[must_use]
    pub fn read() -> Option<Self> {
        Some(Self::parse(&fs::read_to_string(state_path()).ok()?))
    }

    /// Remplace l'état publié.
    ///
    /// # Errors
    ///
    /// Si le dossier du service n'existe pas.
    pub fn publish(&self) -> io::Result<()> {
        let path = state_path();
        let temporary = path.with_extension("nouveau");
        fs::write(&temporary, self.to_text())?;
        fs::rename(&temporary, path)
    }

    /// Relit ce qu'écrit `to_text`. Une ligne inconnue est ignorée.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut state = Self::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('\t')) {
            match key {
                "etape" => state.phase = value_of(&PHASES, value),
                "carte" => state.card = value_of(&CARDS, value),
                "code" => state.check = value_of(&CHECKS, value),
                "essais" => state.tries = value.parse().ok(),
                "reseau" => {
                    let mut words = value.splitn(3, ' ');
                    let mut word = || words.next().unwrap_or_default();
                    state.network = Some(Network {
                        signal: word().parse().unwrap_or(0).min(4),
                        kind: word().to_owned(),
                        name: word().to_owned(),
                    });
                }
                "version" => state.version = Some(value.to_owned()),
                "probleme" => state.problem = Some(value.to_owned()),
                _ => {}
            }
        }
        state
    }

    /// Une ligne par information.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = format!(
            "etape\t{}\ncarte\t{}\n",
            name_of(&PHASES, &self.phase),
            name_of(&CARDS, &self.card)
        );
        let tries = self.tries.map(|tries| tries.to_string());
        let network = self.network.as_ref();
        let network = network.map(|n| format!("{} {} {}", n.signal, n.kind, n.name));
        let check = name_of(&CHECKS, &self.check);
        let check = (!check.is_empty()).then(|| check.to_owned());
        for (key, value) in [
            ("essais", &tries),
            ("code", &check),
            ("reseau", &network),
            ("version", &self.version),
            ("probleme", &self.problem),
        ] {
            if let Some(value) = value {
                // Une réponse de la puce ne doit pas passer pour une autre ligne.
                let value = value.replace(char::is_control, " ");
                text.extend([key, "\t", &value, "\n"]);
            }
        }
        text
    }
}

/// Ce qu'on peut demander au service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Réveiller la puce.
    TurnOn,
    /// L'endormir.
    TurnOff,
    /// Le code PIN de la carte.
    Pin(Code),
    /// Le code PUK de l'opérateur, puis un nouveau code PIN.
    Puk(Code, Code),
}

impl Order {
    /// Envoie l'ordre au service.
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

    /// Relit un ordre envoyé.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let code = |text: &str, lengths| {
            let code = Code(text.to_owned());
            code.is_plausible(lengths).then_some(code)
        };
        match *text.split(' ').collect::<Vec<_>>() {
            ["reveiller"] => Some(Self::TurnOn),
            ["endormir"] => Some(Self::TurnOff),
            ["pin", pin] => Some(Self::Pin(code(pin, PIN)?)),
            ["puk", puk, pin] => Some(Self::Puk(code(puk, PUK)?, code(pin, PIN)?)),
            _ => None,
        }
    }

    /// L'ordre en toutes lettres.
    #[must_use]
    pub fn to_text(&self) -> String {
        match self {
            Self::TurnOn => "reveiller".to_owned(),
            Self::TurnOff => "endormir".to_owned(),
            Self::Pin(pin) => format!("pin {}", pin.0),
            Self::Puk(puk, pin) => format!("puk {} {}", puk.0, pin.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_survives_a_round_trip() {
        for (card, _) in CARDS {
            let state = State {
                phase: Phase::On,
                card,
                tries: Some(3),
                network: Some(Network {
                    name: "Mobile du quai".to_owned(),
                    signal: 3,
                    kind: "4G".to_owned(),
                }),
                check: Check::Refused,
                version: Some("MOLY.LR12A".to_owned()),
                problem: Some("Rien ne va.".to_owned()),
            };
            assert_eq!(State::parse(&state.to_text()), state);
        }
        assert_eq!(State::parse(""), State::default());
    }

    #[test]
    fn a_version_cannot_forge_a_line() {
        let state = State {
            version: Some("A\ncarte\tprete".to_owned()),
            ..State::default()
        };
        assert_eq!(State::parse(&state.to_text()).card, Card::Unknown);
    }

    #[test]
    fn orders_survive_a_round_trip() {
        let code = |code: &str| Code(code.to_owned());
        for order in [
            Order::TurnOn,
            Order::TurnOff,
            Order::Pin(code("0000")),
            Order::Puk(code("12345678"), code("4321")),
        ] {
            assert_eq!(Order::parse(&order.to_text()), Some(order));
        }
        // Ce qui n'est pas un code ne doit pas devenir une commande.
        for wrong in ["danser", "pin", "pin 12", "pin 12\"4", "puk 1234 1234"] {
            assert_eq!(Order::parse(wrong), None);
        }
        assert_eq!(format!("{:?}", Order::Pin(code("0000"))), "Pin(Code(…))");
    }
}

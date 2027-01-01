//! Ce que le service Wi-Fi dit de son état, et les ordres qu'il accepte.
//!
//! L'état est un fichier que le service remplace à chaque changement. Un ordre est un
//! message envoyé à sa prise. Seul root peut lire l'un et écrire à l'autre.

use std::{
    fmt, fs, io,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
};

/// Dossier du service, effacé à chaque démarrage.
pub const FOLDER: &str = "/run/wifi";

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

/// Nom d'un réseau : des octets, presque toujours du texte.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(pub Vec<u8>);

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // N'importe qui peut choisir un nom : il ne doit pas commander le terminal.
        let clean = |c: char| if c.is_control() { '\u{fffd}' } else { c };
        let text = String::from_utf8_lossy(&self.0);
        f.write_str(&text.chars().map(clean).collect::<String>())
    }
}

/// Protection d'un réseau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    /// Sans mot de passe : tout ce qui n'est pas chiffré se lit aux alentours.
    Open,
    /// Mot de passe, avec WPA2.
    Wpa2,
    /// WEP ou premier WPA : trop ancien pour Rustine.
    Old,
    /// WPA3 obligatoire : pas encore géré.
    Wpa3,
    /// Compte d'entreprise : pas géré.
    Enterprise,
}

const SECURITIES: [(Security, &str); 5] = [
    (Security::Open, "ouvert"),
    (Security::Wpa2, "WPA2"),
    (Security::Old, "ancien"),
    (Security::Wpa3, "WPA3"),
    (Security::Enterprise, "entreprise"),
];

impl Security {
    /// Vrai si Rustine sait s'y connecter.
    #[must_use]
    pub fn is_supported(self) -> bool {
        matches!(self, Self::Open | Self::Wpa2)
    }

    /// Nom à afficher.
    #[must_use]
    pub fn label(self) -> &'static str {
        name_of(&SECURITIES, &self)
    }
}

/// Étape de la connexion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Radio éteinte.
    #[default]
    Off,
    /// La puce s'allume.
    Starting,
    /// Radio allumée, sans réseau.
    On,
    /// Connexion en cours, adresse IP comprise.
    Connecting,
    /// Connecté, avec une adresse IP.
    Connected,
}

const PHASES: [(Phase, &str); 5] = [
    (Phase::Off, "eteint"),
    (Phase::Starting, "demarrage"),
    (Phase::On, "allume"),
    (Phase::Connecting, "connexion"),
    (Phase::Connected, "connecte"),
];

/// Ce que la connexion en cours attend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// La réponse de la borne.
    #[default]
    Answer,
    /// La vérification du mot de passe.
    Password,
    /// Une adresse IP.
    Address,
}

const STEPS: [(Step, &str); 3] = [
    (Step::Answer, "borne"),
    (Step::Password, "cle"),
    (Step::Address, "adresse"),
];

fn name_of<T: PartialEq>(names: &[(T, &'static str)], wanted: &T) -> &'static str {
    names
        .iter()
        .find_map(|(value, name)| (value == wanted).then_some(*name))
        .unwrap_or_default()
}

fn value_of<T: Copy>(names: &[(T, &str)], wanted: &str) -> Option<T> {
    names
        .iter()
        .find_map(|(value, name)| (*name == wanted).then_some(*value))
}

/// Un réseau à portée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// Son nom.
    pub name: Name,
    /// Force du signal, en dBm.
    pub signal: i32,
    /// Sa protection.
    pub security: Security,
    /// Vrai si Rustine s'y est déjà connectée.
    pub known: bool,
}

/// État du Wi-Fi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Étape.
    pub phase: Phase,
    /// Étape d'une connexion en cours.
    pub step: Step,
    /// Réseau de la connexion, en cours ou établie.
    pub current: Option<Name>,
    /// Adresse IP.
    pub address: Option<String>,
    /// Dernier problème, à montrer.
    pub problem: Option<String>,
    /// Vrai si ce problème est un mot de passe refusé.
    pub refused: bool,
    /// Vrai pendant une recherche de réseaux.
    pub searching: bool,
    /// Réseaux trouvés, du plus proche au plus lointain.
    pub networks: Vec<Network>,
}

impl State {
    /// Lit l'état publié. `None` si le service ne tourne pas.
    #[must_use]
    pub fn read() -> Option<Self> {
        Some(Self::parse(&fs::read_to_string(state_path()).ok()?))
    }

    /// Relit ce qu'écrit `to_text`. Une ligne inconnue est ignorée.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut state = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('\t') else {
                continue;
            };
            match key {
                "etape" => state.phase = value_of(&PHASES, value).unwrap_or_default(),
                "attente" => state.step = value_of(&STEPS, value).unwrap_or_default(),
                "refus" => state.refused = true,
                "courant" => state.current = unhex(value).map(Name),
                "adresse" => state.address = Some(value.to_owned()),
                "probleme" => state.problem = Some(value.to_owned()),
                "recherche" => state.searching = true,
                "reseau" => state.networks.extend(parse_network(value)),
                _ => {}
            }
        }
        state
    }

    /// Une ligne par information.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = format!("etape\t{}\n", name_of(&PHASES, &self.phase));
        let mut line = |key: &str, value: &str| {
            text.extend([key, "\t", value, "\n"]);
        };
        if self.phase == Phase::Connecting {
            line("attente", name_of(&STEPS, &self.step));
        }
        if self.refused {
            line("refus", "");
        }
        if let Some(name) = &self.current {
            line("courant", &hex(&name.0));
        }
        if let Some(address) = &self.address {
            line("adresse", address);
        }
        if let Some(problem) = &self.problem {
            line("probleme", problem);
        }
        if self.searching {
            line("recherche", "");
        }
        for network in &self.networks {
            let value = format!(
                "{}\t{}\t{}\t{}",
                hex(&network.name.0),
                network.signal,
                network.security.label(),
                u8::from(network.known)
            );
            line("reseau", &value);
        }
        text
    }
}

fn parse_network(line: &str) -> Option<Network> {
    let mut fields = line.split('\t');
    Some(Network {
        name: Name(unhex(fields.next()?)?),
        signal: fields.next()?.parse().ok()?,
        security: value_of(&SECURITIES, fields.next()?)?,
        known: fields.next()? == "1",
    })
}

/// Mot de passe. Il n'apparaît dans aucun message, même de débogage.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(caché)")
    }
}

/// Ce qu'on peut demander au service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Allumer la radio, et se connecter à un réseau connu.
    TurnOn,
    /// Éteindre la radio.
    TurnOff,
    /// Chercher les réseaux.
    Search,
    /// Se connecter. Sans mot de passe, le réseau doit être connu ou ouvert.
    Connect(Name, Option<Secret>),
    /// Abandonner la connexion en cours, sans oublier le réseau.
    Cancel,
    /// Oublier un réseau.
    Forget(Name),
    /// Adresse obtenue, ou perdue. Envoyé par le script de `udhcpc`.
    Address(Option<String>),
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

    /// Relit ce qu'écrit `to_text`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut fields = text.splitn(3, '\t');
        let verb = fields.next()?;
        let mut name = || unhex(fields.next()?).map(Name);
        Some(match verb {
            "allumer" => Self::TurnOn,
            "eteindre" => Self::TurnOff,
            "chercher" => Self::Search,
            "annuler" => Self::Cancel,
            "oublier" => Self::Forget(name()?),
            "connecter" => {
                let name = name()?;
                Self::Connect(name, fields.next().map(|secret| Secret(secret.to_owned())))
            }
            "adresse" => Self::Address(fields.next().map(str::to_owned)),
            _ => return None,
        })
    }

    fn to_text(&self) -> String {
        match self {
            Self::TurnOn => "allumer".to_owned(),
            Self::TurnOff => "eteindre".to_owned(),
            Self::Search => "chercher".to_owned(),
            Self::Cancel => "annuler".to_owned(),
            Self::Forget(name) => format!("oublier\t{}", hex(&name.0)),
            Self::Connect(name, None) => format!("connecter\t{}", hex(&name.0)),
            Self::Connect(name, Some(secret)) => {
                format!("connecter\t{}\t{}", hex(&name.0), secret.0)
            }
            Self::Address(None) => "adresse".to_owned(),
            Self::Address(Some(address)) => format!("adresse\t{address}"),
        }
    }
}

/// Écrit des octets en hexadécimal.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    let digit = |value: u8| char::from_digit(value.into(), 16).unwrap_or('0');
    let pair = |byte: &u8| [digit(byte >> 4), digit(byte & 15)];
    bytes.iter().flat_map(pair).collect()
}

/// Relit de l'hexadécimal.
#[must_use]
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|[high, low]| u8::try_from(digit(*high)? * 16 + digit(*low)?).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_survives_a_round_trip() {
        let network = |name: &[u8], security, known| Network {
            name: Name(name.to_vec()),
            signal: -61,
            security,
            known,
        };
        let state = State {
            phase: Phase::Connecting,
            step: Step::Address,
            refused: true,
            current: Some(Name(b"Chez\tFerris\n".to_vec())),
            address: Some("192.168.1.12".to_owned()),
            problem: Some("Mot de passe refusé.".to_owned()),
            searching: true,
            networks: vec![
                network(b"Chez\tFerris\n", Security::Wpa2, true),
                network(&[0xff, 0], Security::Open, false),
            ],
        };
        assert_eq!(State::parse(&state.to_text()), state);
        assert_eq!(State::parse(""), State::default());
    }

    #[test]
    fn orders_survive_a_round_trip_and_hide_the_password() {
        let name = || Name(b"Chez\tFerris".to_vec());
        let secret = Secret("a\tb c".to_owned());
        for order in [
            Order::TurnOn,
            Order::TurnOff,
            Order::Search,
            Order::Cancel,
            Order::Forget(name()),
            Order::Connect(name(), None),
            Order::Connect(name(), Some(secret)),
            Order::Address(None),
            Order::Address(Some("10.0.0.2".to_owned())),
        ] {
            assert_eq!(Order::parse(&order.to_text()), Some(order.clone()));
            assert!(!format!("{order:?}").contains("b c"));
        }
        assert_eq!(Order::parse("connecter\txyz"), None);
        assert_eq!(Order::parse("danser"), None);
    }

    #[test]
    fn a_name_cannot_control_the_terminal() {
        assert_eq!(
            Name(b"\x1b[2J\xc3\xa9".to_vec()).to_string(),
            "\u{fffd}[2Jé"
        );
    }
}

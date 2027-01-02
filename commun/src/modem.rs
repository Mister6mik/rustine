//! Ce que le service du réseau mobile dit de la puce, et les ordres qu'il accepte.
//!
//! Comme pour le Wi-Fi : l'état est un fichier, les ordres arrivent par une prise, et seul root
//! touche à l'un et à l'autre. Ni numéro, ni identifiant de carte ou d'appareil n'y passe.

use std::{
    fs, io,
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

/// État de la puce mobile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Étape.
    pub phase: Phase,
    /// La carte SIM.
    pub card: Card,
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
        for (key, value) in [("version", &self.version), ("probleme", &self.problem)] {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Réveiller la puce.
    TurnOn,
    /// L'endormir.
    TurnOff,
}

const ORDERS: [(Order, &str); 2] = [(Order::TurnOn, "reveiller"), (Order::TurnOff, "endormir")];

impl Order {
    /// Envoie l'ordre au service.
    ///
    /// # Errors
    ///
    /// Si le service ne tourne pas ou ne suit plus.
    pub fn send(self) -> io::Result<()> {
        let socket = UnixDatagram::unbound()?;
        socket.set_nonblocking(true)?;
        socket.send_to(name_of(&ORDERS, &self).as_bytes(), orders_path())?;
        Ok(())
    }

    /// Relit un ordre envoyé.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        ORDERS
            .iter()
            .find_map(|(order, name)| (*name == text).then_some(*order))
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
        for (order, name) in ORDERS {
            assert_eq!(Order::parse(name), Some(order));
        }
        assert_eq!(Order::parse("danser"), None);
    }
}

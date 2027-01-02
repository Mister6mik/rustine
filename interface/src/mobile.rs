//! Le réseau mobile dans les Réglages : la puce, la carte SIM, et de quoi comprendre un échec.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
};

use appli::{icons, protocol::RECEIVED, theme, widgets::Kind};
use commun::modem::{Card, Network, Order, Phase, State};

use crate::page::{Button, End, Item, Lead, Row};

/// Ce que le service raconte d'un réveil, et les messages du noyau.
const REPORTS: [&str; 2] = ["/data/modem.txt", "/data/modem-noyau.txt"];
/// Nom du compte rendu parmi les fichiers reçus.
const COPY: &str = "reseau-mobile.txt";

/// Ce qu'a donné la copie du compte rendu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Copied {
    #[default]
    No,
    Done,
    Failed,
}

/// Réveille ou endort la puce.
pub fn toggle(state: Option<&State>) {
    let off = state.is_none_or(|state| state.phase == Phase::Off);
    let order = if off { Order::TurnOn } else { Order::TurnOff };
    // Un service absent se voit déjà à son état.
    let _ = order.send();
}

/// Le réseau mobile en une phrase.
pub fn summary(state: Option<&State>) -> String {
    let Some(state) = state else {
        return "Indisponible".to_owned();
    };
    match (state.phase, &state.network) {
        (Phase::Off, _) => "Désactivé".to_owned(),
        (Phase::Starting, _) => "La puce se réveille".to_owned(),
        (Phase::On, Some(network)) => name(network).to_owned(),
        (Phase::On, None) => card(state.card).to_owned(),
    }
}

fn card(card: Card) -> &'static str {
    match card {
        Card::Unknown => "Lecture de la carte",
        Card::Absent => "Pas de carte SIM",
        Card::Ready => "Recherche du réseau",
        Card::Pin => "La carte attend son code",
        Card::Puk => "Carte SIM bloquée",
        Card::Broken => "Carte illisible",
    }
}

fn name(network: &Network) -> &str {
    if network.name.is_empty() {
        "Réseau trouvé"
    } else {
        &network.name
    }
}

/// Ce qu'on peut faire sur la page : agir sur la puce, taper le code de la carte, donner le
/// compte rendu à Dépôt.
#[derive(Clone, Copy, Debug)]
pub struct Actions<A> {
    pub toggle: A,
    pub code: A,
    pub copy: A,
}

/// Ce que dit la page quand la puce répond.
fn awake<A: Copy>(state: &State, code: A) -> Vec<Item<A>> {
    let explain = |title: &str, text: &str| Item::Notice(icons::SIM, title.into(), text.into());
    match (state.card, &state.network) {
        (Card::Ready, Some(network)) => {
            let signal = match network.signal {
                0 | 1 => "signal faible",
                2 | 3 => "signal moyen",
                _ => "bon signal",
            };
            let detail = match network.kind.as_str() {
                "" => signal.to_owned(),
                kind => format!("{kind}, {signal}"),
            };
            let row = Row {
                lead: Lead::Choice(true),
                ..Row::reading(name(network), detail).end(End::Signal(network.signal))
            };
            vec![Item::Heading("Connecté".to_owned()), Item::Rows(vec![row])]
        }
        (Card::Pin | Card::Puk, _) => {
            let row = Row::new(card(state.card), "Appuie pour le taper", code);
            let row = row.dot(true).end(End::Open);
            vec![Item::Rows(vec![row.icon(icons::SIM)])]
        }
        (Card::Absent, _) => vec![explain(
            card(state.card),
            "Éteins le téléphone, glisse la carte dans son tiroir, puis rallume-le.",
        )],
        (Card::Ready, None) => vec![explain(
            card(state.card),
            "La première fois, cela peut prendre quelques minutes.",
        )],
        (Card::Unknown, _) => vec![explain(card(state.card), "Un instant.")],
        (Card::Broken, _) => vec![explain(
            card(state.card),
            "Éteins le téléphone et remets la carte en place.",
        )],
    }
}

/// La page.
pub fn items<A: Copy>(state: Option<&State>, copied: Copied, actions: Actions<A>) -> Vec<Item<A>> {
    let phase = state.map_or(Phase::Off, |state| state.phase);
    let detail = match (state, phase) {
        (None, _) => "Indisponible",
        (_, Phase::Off) => "Désactivé",
        (_, Phase::Starting) => "La puce se réveille",
        (_, Phase::On) => "Activé",
    };
    let toggle = actions.toggle;
    let switch = Row {
        switch: state.map(|_| toggle),
        ..Row::new("Réseau mobile", detail, toggle).end(End::Switch(phase != Phase::Off))
    };
    let mut items = vec![Item::Rows(vec![switch])];
    let notice = |title: &str, text: &str| Item::Notice(icons::ALERT, title.into(), text.into());
    if phase == Phase::Starting {
        items.push(Item::Notice(
            icons::SIM,
            "Réveil en cours".to_owned(),
            "Il peut durer deux minutes. Tu peux quitter cette page.".to_owned(),
        ));
    }
    let problem = state.and_then(|state| state.problem.as_ref());
    if let Some(problem) = problem {
        items.push(notice("Le réveil n'a pas marché", problem));
    }
    if let Some(state) = state.filter(|state| state.phase == Phase::On) {
        items.extend(awake(state, actions.code));
        let version = state.version.as_deref().unwrap_or("Inconnue");
        items.push(Item::Rows(vec![Row::reading(
            "Programme de la puce",
            version,
        )]));
    }
    let text = "Les SMS seulement, pour l'instant : ni appels, ni internet mobile. Allumé, le \
                réseau mobile se rallume avec le téléphone, et use un peu plus la batterie.";
    items.push(Item::Text(text.to_owned(), theme::TEXT_SOFT));
    items.push(notice(
        "Rustine n'est pas fiable pour les urgences",
        "Garde un autre téléphone.",
    ));
    match copied {
        Copied::No => {}
        Copied::Done => items.push(Item::Notice(
            icons::INBOX,
            "Compte rendu prêt".to_owned(),
            format!("Ouvre Dépôt, le fichier s'appelle {COPY}."),
        )),
        Copied::Failed => items.push(notice("Copie impossible", "Le détail est au journal.")),
    }
    if copied != Copied::Done && (phase == Phase::On || problem.is_some()) {
        items.push(Item::Buttons(vec![Button {
            label: "Copier le compte rendu",
            icon: None,
            kind: Kind::Secondary,
            action: actions.copy,
        }]));
    }
    items
}

/// Met le compte rendu parmi les fichiers reçus, d'où Dépôt l'envoie à un ordinateur.
pub fn copy_report() -> io::Result<()> {
    let mut text = String::new();
    for path in REPORTS {
        let part = fs::read(path).unwrap_or_default();
        text.extend(["== ", path, "\n", &String::from_utf8_lossy(&part), "\n"]);
    }
    write_new(&Path::new(RECEIVED).join(COPY), &text)
}

/// Écrit un fichier neuf dans un dossier où des applis écrivent aussi : si l'une y a mis un lien,
/// il est retiré sans être suivi.
fn write_new(path: &Path, text: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o664)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.set_permissions(fs::Permissions::from_mode(0o664))
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::fs::symlink, process};

    use super::*;

    #[test]
    fn a_report_never_follows_a_link() -> io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-mobile-{}", process::id()));
        fs::create_dir_all(&folder)?;
        let (secret, report) = (folder.join("code"), folder.join(COPY));
        fs::write(&secret, "1234")?;
        symlink(&secret, &report)?;
        write_new(&report, "récit")?;
        write_new(&report, "autre récit")?;
        assert_eq!(fs::read_to_string(&secret)?, "1234");
        assert_eq!(fs::read_to_string(&report)?, "autre récit");
        fs::remove_dir_all(folder)
    }
}

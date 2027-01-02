//! L'écran « Rustine » des réglages : la version, la suivante, et ce qui empêche d'y passer.

use appli::{
    canvas::Canvas,
    clock::Clock,
    dial::{Dial, View},
    icons,
    protocol::Header,
    theme::{self, MARGIN},
    units,
    widgets::{Kind, TOUCH, Touch},
};
use versions::Release;

use crate::{
    app::TOP,
    page::{Button, End, Hit, Item, Page, Row},
    phone::{Errand, Phone, Stop, is_low},
    poster::Poster,
    updates::{Problem, Stage, Updates},
};

/// Le bouton reste en bas de l'écran, même quand la page défile.
const FOOT: f32 = TOUCH + 2.0 * MARGIN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Search,
    Download,
    Install,
    GoBack(u32),
    Cable,
    Leave(Exit),
}

/// Où va l'utilisateur en quittant l'écran par un bouton.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// « Plus tard ».
    Settings,
    Wifi,
    Journal,
}

/// L'écran, son bouton du bas et son cadran.
#[derive(Debug, Default)]
pub struct VersionPage {
    page: Page<Action>,
    foot: Page<Action>,
    dial: Dial,
    /// Vrai si le cadran est à l'écran.
    dialing: Option<bool>,
    /// Version qui se télécharge, pour l'en-tête.
    downloading: Option<u32>,
}

impl VersionPage {
    pub fn header(&self) -> Header {
        let number = self.downloading.map(|number| format!("Rustine {number}"));
        let title = number.unwrap_or_else(|| "Rustine".to_owned());
        Header {
            back: true,
            ..Header::new(&title)
        }
    }

    pub fn release(&mut self) {
        self.page.release();
        self.foot.release();
        self.dial.release();
    }

    pub fn touch(&mut self, touch: Touch, phone: &mut Phone) -> Option<Exit> {
        if let Stage::Downloading(..) = phone.updates.stage() {
            if self.dial.touch(touch) {
                phone.updates.cancel();
            }
            return None;
        }
        let hit = self.page.touch(touch).or_else(|| self.foot.touch(touch));
        let Some(Hit::Chosen(action)) = hit else {
            return None;
        };
        match action {
            Action::Search => phone.updates.search(),
            Action::Download => phone.updates.download(),
            // La charge a pu baisser depuis le dernier dessin.
            Action::Install if missing_charge(phone).is_none() => {
                phone.errand = Some(Errand::Install);
            }
            Action::Install => {}
            Action::GoBack(number) => phone.errand = Some(Errand::GoBack(number)),
            Action::Cable => phone.errand = Some(Errand::Stop(Stop::Fastboot)),
            Action::Leave(exit) => return Some(exit),
        }
        None
    }

    pub fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool) {
        let stage = phone.updates.stage();
        let dialing = matches!(stage, Stage::Downloading(..));
        self.downloading = match stage {
            Stage::Downloading(release, _) => Some(release.number),
            _ => None,
        };
        let full = full || self.dialing != Some(dialing);
        if self.dialing.replace(dialing) != Some(dialing) {
            self.release();
        }
        if let Stage::Downloading(release, received) = stage {
            let view = View {
                icon: &icons::RUSTINE,
                progress: (received, Some(release.size)),
                installing: false,
                lasting: true,
            };
            self.dial.draw(canvas, TOP, &view, full);
            return;
        }
        let (items, buttons) = content(phone, stage, now());
        let bottom = canvas.height();
        self.page.set(items);
        self.foot.set(vec![Item::Buttons(buttons)]);
        self.page.draw(canvas, (TOP, bottom - FOOT), full);
        self.foot.draw(canvas, (bottom - FOOT, bottom), full);
    }
}

/// Secondes depuis 1970.
pub fn now() -> i64 {
    let elapsed = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    i64::try_from(elapsed.as_secs()).unwrap_or_default()
}

/// Charge restante, s'il en faut plus pour installer.
fn missing_charge(phone: &Phone) -> Option<u32> {
    let battery = phone.status.battery.as_ref()?;
    is_low(battery).then_some(battery.percent)
}

/// Ce que montre la page, puis ses boutons.
fn content(phone: &Phone, stage: Stage<'_>, now: i64) -> (Vec<Item<Action>>, Vec<Button<Action>>) {
    let updates = &phone.updates;
    let (mut items, buttons) = match stage {
        Stage::Available(release) => available(phone, release),
        Stage::Ready(release) => ready(phone, release),
        _ => up_to_date(updates, now),
    };
    let mut rows = Vec::new();
    if let Some(number) = updates.before() {
        let name = format!("Revenir à Rustine {number}");
        let row = Row::new(
            name,
            "La version d'avant est gardée",
            Action::GoBack(number),
        );
        rows.push(row.icon(icons::REBOOT).end(End::Open));
    }
    let cable = Row::new("Installer par câble", "Avec un ordinateur", Action::Cable);
    rows.push(cable.icon(icons::USB).end(End::Open));
    let journal = Row::new(
        "Journal",
        "Ce que Rustine a fait",
        Action::Leave(Exit::Journal),
    );
    rows.push(journal.icon(icons::JOURNAL).end(End::Open));
    items.push(Item::Rows(rows));
    (items, buttons)
}

fn button(label: &'static str, kind: Kind, action: Action) -> Button<Action> {
    Button {
        label,
        icon: None,
        kind,
        action,
    }
}

fn up_to_date(updates: &Updates, now: i64) -> (Vec<Item<Action>>, Vec<Button<Action>>) {
    let date = updates.searched_at();
    let label = if date.is_some() {
        "À jour"
    } else {
        "Installée"
    };
    let mut items = vec![Item::Poster(Poster {
        number: updates.running().unwrap_or_default(),
        label: label.to_owned(),
        done: true,
        fresh: false,
    })];
    let searching = updates.is_searching();
    let failed = updates.problem() == Some(Problem::Search) && !searching;
    if failed {
        items.push(Item::Notice(
            icons::ALERT,
            "Je n'ai pas pu chercher".to_owned(),
            "Réessaie plus tard.".to_owned(),
        ));
    }
    let habit = "Rustine regarde une fois par jour.";
    let words = date.map_or_else(
        || habit.to_owned(),
        |date| {
            let (day, time) = (Clock::day(date, now), Clock::at(date).time());
            let day = match day.as_str() {
                "Aujourd'hui" => "aujourd'hui".to_owned(),
                "Hier" => "hier".to_owned(),
                _ => format!("le {day}"),
            };
            format!("Dernière recherche {day} à {time}. {habit}")
        },
    );
    items.push(Item::Text(words, theme::TEXT_SOFT));
    let search = if searching {
        button("Recherche…", Kind::Disabled, Action::Search)
    } else if failed {
        button("Réessayer", Kind::Secondary, Action::Search)
    } else {
        button("Chercher", Kind::Secondary, Action::Search)
    };
    (items, vec![search])
}

fn poster(release: &Release, ready: bool) -> Item<Action> {
    Item::Poster(Poster {
        number: release.number,
        label: if ready {
            "Prête".to_owned()
        } else {
            units::size(release.size)
        },
        done: ready,
        fresh: true,
    })
}

fn news(items: &mut Vec<Item<Action>>, release: &Release) {
    if !release.news.is_empty() {
        items.push(Item::News(release.news.clone()));
    }
}

fn available(phone: &Phone, release: &Release) -> (Vec<Item<Action>>, Vec<Button<Action>>) {
    let updates = &phone.updates;
    let problem = updates.problem();
    let gone = problem == Some(Problem::Gone);
    let notice = |icon, title: &str, detail: String| Item::Notice(icon, title.to_owned(), detail);
    let (notice, button) = if gone && updates.is_searching() {
        (None, button("Recherche…", Kind::Disabled, Action::Search))
    } else if gone {
        let title = "Cette version n'est plus en ligne";
        let detail = "Une autre l'a sans doute remplacée.".to_owned();
        (
            Some(notice(icons::ALERT, title, detail)),
            button("Chercher", Kind::Secondary, Action::Search),
        )
    } else if !phone.status.wifi {
        let detail = format!("Connecte-toi pour télécharger Rustine {}.", release.number);
        (
            Some(notice(icons::WIFI, "Pas de Wi-Fi", detail)),
            button("Réglages Wi-Fi", Kind::Secondary, Action::Leave(Exit::Wifi)),
        )
    } else {
        let (words, label) = match problem {
            Some(Problem::Cut) => {
                let detail = if updates.kept() > 0 {
                    "Ce qui est reçu est gardé."
                } else {
                    "Il faudra recommencer."
                };
                let words = ("La connexion s'est perdue", detail.to_owned());
                (Some(words), "Reprendre")
            }
            Some(Problem::Damaged) => (
                Some((
                    "Le fichier reçu est abîmé",
                    "Rien n'a été installé.".to_owned(),
                )),
                "Télécharger à nouveau",
            ),
            Some(Problem::NoRoom(bytes)) => (
                Some((
                    "Pas assez de place",
                    format!("Il manque {}.", units::size(bytes)),
                )),
                "Réessayer",
            ),
            Some(Problem::Disk) => (
                Some((
                    "Je n'ai pas pu l'enregistrer",
                    "Le détail est dans le journal.".to_owned(),
                )),
                "Réessayer",
            ),
            _ if updates.kept() > 0 => (None, "Reprendre"),
            _ => (None, "Télécharger"),
        };
        (
            words.map(|(title, detail)| notice(icons::ALERT, title, detail)),
            button(label, Kind::Main, Action::Download),
        )
    };
    let mut items = vec![poster(release, false)];
    items.extend(notice);
    news(&mut items, release);
    (items, vec![button])
}

fn ready(phone: &Phone, release: &Release) -> (Vec<Item<Action>>, Vec<Button<Action>>) {
    let missing = missing_charge(phone);
    let notice = if let Some(percent) = missing {
        Item::Notice(
            icons::BATTERY,
            "Branche le téléphone".to_owned(),
            format!("Il faut 20 % de batterie pour installer. Il en reste {percent}."),
        )
    } else if phone.updates.problem() == Some(Problem::Disk) {
        Item::Notice(
            icons::ALERT,
            "Je n'ai pas pu l'installer".to_owned(),
            "Le détail est dans le journal.".to_owned(),
        )
    } else {
        Item::Notice(
            icons::REBOOT,
            "Le téléphone va redémarrer".to_owned(),
            "Tes notes et tes réglages restent là. Les applis ouvertes seront fermées.".to_owned(),
        )
    };
    let mut items = vec![poster(release, true), notice];
    news(&mut items, release);
    let install = if missing.is_some() {
        Kind::Disabled
    } else {
        Kind::Main
    };
    let later = Action::Leave(Exit::Settings);
    (
        items,
        vec![
            button("Plus tard", Kind::Secondary, later),
            button("Installer", install, Action::Install),
        ],
    )
}

/// La version en une phrase, et vrai si une autre attend.
pub fn summary(updates: &Updates) -> (String, bool) {
    let (number, words) = match updates.stage() {
        Stage::UpToDate if updates.searched_at().is_some() => return ("À jour".to_owned(), false),
        Stage::UpToDate => return ("Installée".to_owned(), false),
        Stage::Available(release) => (release.number, "disponible"),
        Stage::Downloading(release, _) => (release.number, "en chemin"),
        Stage::Ready(release) => (release.number, "prête"),
    };
    // Une version déjà écartée ne se rappelle pas à l'utilisateur.
    let calls = !updates.is_skipped(number);
    (format!("La {number} {words}"), calls)
}

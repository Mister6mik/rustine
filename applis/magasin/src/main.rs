//! Magasin : la liste des applis de Rustine, leur fiche, et l'ajout par adresse.
//!
//! Il télécharge et vérifie, mais n'installe rien : l'interface pose la question, relit le
//! paquet et fait le travail.

mod address;
mod catalogue;
mod fetch;
mod list;
mod poster;
mod sheet;

use std::{
    fs,
    path::PathBuf,
    process::ExitCode,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use appli::{
    canvas::Canvas,
    dial::{self, Dial},
    icons::{self, Icon},
    program::{About, Access, Activity, Event, Header, Needs, Outcome, Program, System, Wanted},
    protocol::STORE,
    units,
    widgets::{Kind, Touch},
};
use paquet::host;
use reseau::Trouble;
#[cfg(not(feature = "essai"))]
use reseau::{download, get};

use address::{Address, complete};
use catalogue::{Entry, Installed, Paper, State, installed};
use fetch::{Failure, Fetch, Found, Promise, Source};
use list::{List, Listing, Wish};
use poster::Label;
use sheet::{Act, Button, Sheet};

/// Où sont la liste et ses paquets.
const ADDRESS: &str = "https://raw.githubusercontent.com/Mister6mik/rustine/main/magasin";
/// Une liste plus longue n'en est pas une.
#[cfg(not(feature = "essai"))]
const LONGEST: u64 = 1_000_000;
/// Une liste plus vieille est relue à l'ouverture.
const OLD: Duration = Duration::from_secs(600);
/// Temps entre deux regards sur une réponse attendue, affiché ou caché.
const GLANCE: Duration = Duration::from_millis(100);
const HIDDEN: Duration = Duration::from_millis(500);
/// Confirme une installation, en millisecondes.
const DISCREET: u16 = 30;
/// Hauteur de l'affiche d'une fiche et haut de son icône, puis les mêmes avant un ajout.
const TALL: (f32, f32) = (184.0, 24.0);
const SHORT: (f32, f32) = (148.0, 6.0);

#[cfg(not(feature = "essai"))]
const SOURCE: Source = Source {
    list: || get(&format!("{ADDRESS}/liste.json"), LONGEST),
    package: |address, receive| download(address, paquet::LARGEST, receive),
};

/// Des fichiers du téléphone à la place de GitHub, qui arrivent lentement.
#[cfg(feature = "essai")]
const SOURCE: Source = Source {
    list: || fs::read("/data/essai/liste.json").map_err(|_| Trouble::Status(404)),
    package: |address, receive| {
        let name = address.rsplit('/').next().unwrap_or_default();
        let data = fs::read(format!("/data/essai/{name}")).map_err(|_| Trouble::Status(404))?;
        for piece in data.chunks(data.len().div_ceil(20)) {
            if !receive(piece, Some(data.len() as u64)) {
                return Err(Trouble::Stopped);
            }
            thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    },
};

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(
        SOURCE,
        Folders {
            own: PathBuf::from("."),
            installed: PathBuf::from("/data/applis"),
            system: PathBuf::from("/applis"),
            data: PathBuf::from("/data/donnees"),
        },
    ))
}

/// Les dossiers que lit le magasin. Il n'écrit que dans le sien.
struct Folders {
    own: PathBuf,
    installed: PathBuf,
    system: PathBuf,
    data: PathBuf,
}

/// Ce qui est à l'écran.
enum Screen {
    List,
    /// La fiche de l'appli de cet identifiant.
    Sheet(String),
    Address(Address),
    /// Le paquet d'une adresse arrive.
    Searching,
    /// Ce qui a été trouvé à cette adresse.
    Found(String, Found),
}

/// Ce qui est en cours : une seule chose à la fois.
enum Work {
    /// L'interface demande si l'utilisateur veut cette appli de la liste.
    Asking(Entry),
    Fetching(Fetch, Entry),
    /// L'interface installe.
    Installing(Entry),
    /// Un paquet arrive de cette adresse.
    Searching(Fetch, String),
    /// L'interface demande s'il faut installer l'appli trouvée, puis l'installe.
    Adding(String),
    Removing,
}

struct App {
    source: Source,
    folders: Folders,
    listing: Listing,
    /// Liste attendue, et dernière lecture.
    reading: Option<Receiver<Result<Vec<u8>, Trouble>>>,
    read_at: Option<Instant>,
    installed: Vec<Installed>,
    screen: Screen,
    list: List,
    sheet: Sheet,
    dial: Dial,
    work: Option<Work>,
    /// Ce que le téléphone sait de l'appli de la fiche.
    about: Option<About>,
    /// Ce qui a mal tourné, et pour quelle appli.
    problem: Option<(String, String)>,
    /// Où en est le téléchargement, en quelques lettres.
    progress: String,
    /// Icône d'une appli encore inconnue.
    link: Icon,
    visible: bool,
    redraw: bool,
}

impl App {
    fn new(source: Source, folders: Folders) -> Self {
        fetch::clean(&folders.own);
        Self {
            installed: installed(&folders.installed),
            source,
            folders,
            listing: Listing::Reading,
            reading: None,
            read_at: None,
            screen: Screen::List,
            list: List::default(),
            sheet: Sheet::default(),
            dial: Dial::default(),
            work: None,
            about: None,
            problem: None,
            progress: String::new(),
            link: icons::LINK,
            visible: false,
            redraw: true,
        }
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.sheet = Sheet::default();
        self.dial = Dial::default();
        self.redraw = true;
    }

    fn open_sheet(&mut self, id: String, system: &mut System) {
        system.about(&id);
        self.about = None;
        self.show(Screen::Sheet(id));
    }

    /// Lit la liste, si elle est vieille ou si `now`.
    fn read_list(&mut self, now: bool) {
        let fresh = self.read_at.is_some_and(|when| when.elapsed() < OLD);
        let known = matches!(self.listing, Listing::Known(_));
        if self.reading.is_some() || (fresh && known && !now) {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let list = self.source.list;
        thread::spawn(move || {
            let _ = sender.send(list());
        });
        self.reading = Some(receiver);
        if !known {
            self.listing = Listing::Reading;
        }
        self.redraw = true;
    }

    fn receive_list(&mut self) {
        let Some(answer) = &self.reading else {
            return;
        };
        let listing = match answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(list)) => catalogue::read(&list).map_or(Listing::Unreadable, Listing::Known),
            Ok(Err(trouble)) => {
                eprintln!("liste : {trouble}");
                match trouble {
                    Trouble::Unreachable(_) => Listing::Offline,
                    _ => Listing::Unreadable,
                }
            }
            Err(TryRecvError::Disconnected) => Listing::Offline,
        };
        self.reading = None;
        self.read_at = Some(Instant::now());
        // L'ancienne liste vaut mieux que rien.
        let known = matches!(self.listing, Listing::Known(_));
        if !known || matches!(listing, Listing::Known(_)) {
            self.listing = listing;
        }
        self.redraw = true;
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        let Listing::Known(entries) = &self.listing else {
            return None;
        };
        entries.iter().find(|entry| entry.id == id)
    }

    /// Suit le téléchargement en cours.
    fn follow(&mut self, system: &mut System) {
        let Some(Work::Fetching(fetch, _) | Work::Searching(fetch, _)) = &self.work else {
            return;
        };
        let progress = fetch.progress();
        let words = dial::percent(progress).map_or_else(
            || units::amount(progress),
            |percent| format!("{percent}\u{a0}%"),
        );
        if self.progress != words {
            self.progress = words;
            self.redraw |= matches!(self.screen, Screen::List);
        }
        let Some(answer) = fetch.answer() else {
            return;
        };
        self.redraw = true;
        match (self.work.take(), answer) {
            (Some(Work::Fetching(_, entry)), Ok(_)) => {
                system.install(STORE);
                self.work = Some(Work::Installing(entry));
            }
            (Some(Work::Fetching(_, entry)), Err(failure)) => {
                self.problem = Some((entry.id, failure.words()));
            }
            (Some(Work::Searching(_, address)), Ok(found)) => match self.rival(&address, &found) {
                None => self.show(Screen::Found(address, found)),
                Some(problem) => self.refuse(&address, problem.to_owned()),
            },
            (Some(Work::Searching(_, address)), Err(failure)) => {
                let problem = match failure {
                    Failure::Absent | Failure::Damaged => {
                        "Pas d'appli Rustine à cette adresse. Vérifie-la, puis réessaie.".to_owned()
                    }
                    Failure::Lost => {
                        "Le serveur ne répond pas. Vérifie l'adresse et le Wi-Fi.".to_owned()
                    }
                    other => other.words(),
                };
                self.refuse(&address, problem);
            }
            _ => {}
        }
    }

    /// Pourquoi l'appli d'une adresse ne peut pas s'installer : son nom est déjà pris.
    fn rival(&self, address: &str, found: &Found) -> Option<&'static str> {
        let system = installed(&self.folders.system);
        let manifest = &found.manifest;
        let other = |app: &Installed| {
            let same = app.id == manifest.id || app.name == manifest.name;
            same && (app.id != manifest.id || app.origin != address)
        };
        let taken = self.installed.iter().chain(&system).any(other);
        taken.then_some("Une autre appli utilise déjà ce nom.")
    }

    /// Revient à l'adresse tapée, avec ce qui ne va pas.
    fn refuse(&mut self, address: &str, problem: String) {
        let typed = address.trim_start_matches("https://").to_owned();
        fetch::clean(&self.folders.own);
        self.show(Screen::Address(Address::new(typed, Some(problem))));
    }

    fn search(&mut self) {
        let Screen::Address(page) = &self.screen else {
            return;
        };
        match complete(page.typed()) {
            Ok(address) => self.fetch_address(address),
            Err(problem) => {
                let typed = page.typed().to_owned();
                self.show(Screen::Address(Address::new(
                    typed,
                    Some(problem.to_owned()),
                )));
            }
        }
    }

    fn fetch_address(&mut self, address: String) {
        if self.work.is_some() {
            return;
        }
        fetch::clean(&self.folders.own);
        let own = self.folders.own.clone();
        let fetch = Fetch::start(self.source, address.clone(), None, own);
        self.work = Some(Work::Searching(fetch, address));
        self.show(Screen::Searching);
    }

    fn act(&mut self, act: Act, system: &mut System) {
        match (&self.screen, act) {
            (Screen::Sheet(id), Act::Install) if self.work.is_none() => {
                let Some(entry) = self.entry(id).cloned() else {
                    return;
                };
                self.problem = None;
                system.ask_install(Wanted {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                    size: entry.size,
                    internet: entry.internet,
                });
                self.work = Some(Work::Asking(entry));
            }
            (Screen::Sheet(id), Act::Remove) if self.work.is_none() => {
                system.remove(id);
                self.work = Some(Work::Removing);
            }
            (Screen::Sheet(id), Act::Open) => system.open(id),
            (Screen::Sheet(id), Act::Search) => {
                let app = self.installed.iter().find(|app| app.id == *id);
                if let Some(origin) = app.map(|app| app.origin.clone()) {
                    self.fetch_address(origin);
                }
            }
            (Screen::Found(address, found), Act::Accept) if self.work.is_none() => {
                system.install(address);
                self.work = Some(Work::Adding(found.manifest.id.clone()));
            }
            (Screen::Found(..), Act::Refuse) => self.leave(),
            _ => {}
        }
        self.redraw = true;
    }

    /// L'interface a répondu.
    fn settle(&mut self, outcome: Outcome, system: &mut System) {
        const DAMAGED: &str = "Le paquet est refusé. Rien n'a été installé.";
        self.installed = installed(&self.folders.installed);
        self.redraw = true;
        let Some(work) = self.work.take() else {
            return;
        };
        if outcome == Outcome::Done && self.visible {
            system.vibrate(DISCREET);
        }
        match (work, outcome) {
            (Work::Asking(entry), Outcome::Agreed) => {
                fetch::clean(&self.folders.own);
                let promise = Promise {
                    size: entry.size,
                    hash: entry.hash.clone(),
                };
                let address = format!("{ADDRESS}/{}-{}.rustine", entry.id, entry.version);
                let own = self.folders.own.clone();
                let fetch = Fetch::start(self.source, address, Some(promise), own);
                self.work = Some(Work::Fetching(fetch, entry));
                self.dial = Dial::default();
            }
            (Work::Asking(entry) | Work::Installing(entry), Outcome::Failed) => {
                self.problem = Some((entry.id, DAMAGED.to_owned()));
            }
            (Work::Adding(id), Outcome::Done) => self.open_sheet(id, system),
            (Work::Adding(id), Outcome::Failed) => {
                self.problem = Some((id, DAMAGED.to_owned()));
            }
            (Work::Removing, Outcome::Done) => {
                if let Screen::Sheet(id) = &self.screen
                    && self.entry(id).is_none()
                {
                    self.show(Screen::List);
                }
            }
            _ => {}
        }
        // Le paquet installé, ou refusé, ne sert plus.
        if !matches!(self.work, Some(Work::Fetching(..))) && !self.is_found() {
            fetch::clean(&self.folders.own);
        }
        if let Screen::Sheet(id) = &self.screen {
            system.about(id);
        }
    }

    fn is_found(&self) -> bool {
        matches!(self.screen, Screen::Found(..))
    }

    /// Revient d'un écran.
    fn leave(&mut self) {
        let screen = match std::mem::replace(&mut self.screen, Screen::List) {
            Screen::Searching => {
                let address = match self.work.take() {
                    Some(Work::Searching(_, address)) => address,
                    other => {
                        self.work = other;
                        String::new()
                    }
                };
                let typed = address.trim_start_matches("https://").to_owned();
                Screen::Address(Address::new(typed, None))
            }
            Screen::Found(address, _) => {
                fetch::clean(&self.folders.own);
                let typed = address.trim_start_matches("https://").to_owned();
                Screen::Address(Address::new(typed, None))
            }
            _ => Screen::List,
        };
        self.show(screen);
    }

    /// Ce que le cadran montre, si l'écran est celui d'un téléchargement.
    fn dial_view(&self) -> Option<dial::View<'_>> {
        match (&self.screen, &self.work) {
            (Screen::Sheet(id), Some(Work::Fetching(fetch, entry))) if entry.id == *id => {
                Some(dial::View {
                    icon: &entry.icon,
                    progress: fetch.progress(),
                    installing: false,
                    lasting: true,
                })
            }
            (Screen::Sheet(id), Some(Work::Installing(entry))) if entry.id == *id => {
                Some(dial::View {
                    icon: &entry.icon,
                    progress: (entry.size, Some(entry.size)),
                    installing: true,
                    lasting: true,
                })
            }
            (Screen::Searching, Some(Work::Searching(fetch, _))) => Some(dial::View {
                icon: &self.link,
                progress: fetch.progress(),
                installing: false,
                lasting: false,
            }),
            _ => None,
        }
    }

    fn sheet_view<'a>(&'a self, id: &str) -> Option<sheet::View<'a>> {
        let app = self.installed.iter().find(|app| app.id == id);
        let entry = self.entry(id);
        let state = match (entry, app) {
            (Some(entry), _) => State::of(entry, &self.installed),
            (None, Some(_)) => State::Installed,
            (None, None) => return None,
        };
        let by_hand = app.is_some_and(list::is_from_address);
        let problem = self.problem.as_ref().filter(|(known, _)| known == id);
        let mut facts = Vec::new();
        let mut buttons = Vec::new();
        let main = |act, label| Button {
            act,
            label,
            icon: None,
            // Un seul téléchargement à la fois.
            kind: if self.work.is_some() && act != Act::Open {
                Kind::Disabled
            } else {
                Kind::Main
            },
        };
        let asks = |internet| if internet { "Elle demandera" } else { "Jamais" };
        if let Some(app) = app.filter(|_| by_hand) {
            let from = host(&app.origin).unwrap_or("Ajoutée à la main");
            facts.push(("Vient de", from.to_owned()));
        }
        match (state, entry, app) {
            (State::Update, Some(entry), Some(app)) => {
                facts.push((
                    "Version",
                    format!("{}, puis {}", app.version, entry.version),
                ));
                facts.push(("Taille", units::size(entry.size)));
                facts.push(("Internet", asks(entry.internet).to_owned()));
            }
            (State::Missing, Some(entry), _) => {
                facts.push(("Version", entry.version.clone()));
                facts.push(("Taille", units::size(entry.size)));
                facts.push(("Internet", asks(entry.internet).to_owned()));
            }
            (_, _, Some(app)) => {
                facts.push(("Version", app.version.clone()));
                let files = self.about.map_or(String::new(), |about| match about.files {
                    0 => "Aucun".to_owned(),
                    files => units::size(files),
                });
                facts.push(("Ses fichiers", files));
                let access = self.about.map_or(Access::Unknown, |about| about.access);
                let internet = match access {
                    _ if !app.internet => "Jamais",
                    Access::Unknown => "Elle demandera",
                    Access::Refused => "Refusé",
                    Access::Allowed => "Autorisé",
                };
                facts.push(("Internet", internet.to_owned()));
            }
            _ => {}
        }
        if app.is_some() {
            buttons.push(Button {
                icon: Some(icons::TRASH),
                kind: Kind::Secondary,
                ..main(Act::Remove, "Retirer")
            });
        }
        buttons.push(match state {
            State::Missing => main(Act::Install, "Installer"),
            State::Update => main(Act::Install, "Mettre à jour"),
            State::Installed => main(Act::Open, "Ouvrir"),
        });
        let news = entry.filter(|entry| state == State::Update && !entry.news.is_empty());
        let kept = state == State::Missing && self.has_kept_files(id);
        Some(sheet::View {
            paper: match entry {
                Some(entry) => entry.paper,
                None if by_hand => Paper::GREY,
                None => Paper::PALE,
            },
            icon: entry
                .map(|entry| &entry.icon)
                .or(app.map(|app| &app.icon))?,
            poster: TALL,
            label: Some(Label::State(state)),
            warning: false,
            problem: problem.map(|(_, words)| words.as_str()),
            heading: news.map(|_| "Nouveau"),
            words: news
                .map(|entry| entry.news.as_str())
                .or(entry.map(|entry| entry.description.as_str())),
            note: kept.then_some("Ses fichiers sont encore là."),
            facts,
            more: app
                .filter(|app| host(&app.origin).is_some())
                .map(|_| (Act::Search, "Chercher une mise à jour")),
            buttons,
        })
    }

    /// Vrai si une appli de la liste, retirée, retrouvera ses fichiers.
    fn has_kept_files(&self, id: &str) -> bool {
        let data = &self.folders.data;
        let owner = fs::read_to_string(data.join(format!(".{id}.origine")));
        data.join(id).exists() && owner.map_or(true, |owner| owner == STORE)
    }

    fn found_view<'a>(&'a self, address: &str, found: &'a Found) -> sheet::View<'a> {
        let manifest = &found.manifest;
        let old = self.installed.iter().find(|app| app.id == manifest.id);
        let version = old.map_or_else(
            || manifest.version.clone(),
            |old| format!("{}, puis {}", old.version, manifest.version),
        );
        let internet = if manifest.internet {
            "Elle demandera"
        } else {
            "Jamais"
        };
        let problem = (self.problem.as_ref()).filter(|(known, _)| *known == manifest.id);
        // Aucun des deux boutons n'est mis en avant.
        let button = |act, label| Button {
            act,
            label,
            icon: None,
            kind: Kind::Secondary,
        };
        sheet::View {
            paper: Paper::GREY,
            icon: &found.icon,
            poster: SHORT,
            label: None,
            warning: true,
            problem: problem.map(|(_, words)| words.as_str()),
            heading: None,
            words: None,
            note: None,
            facts: vec![
                ("Vient de", host(address).unwrap_or_default().to_owned()),
                ("Version", version),
                ("Taille", units::size(found.size)),
                ("Internet", internet.to_owned()),
            ],
            more: None,
            buttons: vec![
                button(Act::Refuse, "Annuler"),
                button(Act::Accept, "Installer"),
            ],
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let name = match &self.screen {
            Screen::List => return Header::new("Magasin"),
            Screen::Sheet(id) => {
                let app = self.installed.iter().find(|app| app.id == *id);
                let entry = self.entry(id).map(|entry| &entry.name);
                entry
                    .or(app.map(|app| &app.name))
                    .map_or("Magasin", String::as_str)
            }
            Screen::Address(_) | Screen::Searching => "Ajouter",
            Screen::Found(_, found) => &found.manifest.name,
        };
        Header {
            back: true,
            ..Header::new(name)
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: matches!(self.screen, Screen::Address(_)),
            awake: matches!(self.work, Some(Work::Fetching(..) | Work::Searching(..))),
            ..Needs::default()
        }
    }

    fn activity(&self) -> Option<Activity> {
        let name = match &self.work {
            Some(Work::Fetching(_, entry) | Work::Installing(entry)) => entry.name.as_str(),
            Some(Work::Searching(..)) => "Une appli",
            _ => return None,
        };
        Some(Activity {
            name: "Téléchargement".to_owned(),
            detail: name.to_owned(),
            loss: "Le téléchargement sera abandonné.".to_owned(),
        })
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if self.dial_view().is_some() {
            if self.dial.touch(touch) {
                if matches!(self.screen, Screen::Searching) {
                    self.leave();
                } else {
                    self.work = None;
                    self.redraw = true;
                }
            }
            return;
        }
        match &mut self.screen {
            Screen::List => match self.list.touch(touch) {
                Some(Wish::Sheet(id)) => self.open_sheet(id, system),
                Some(Wish::Address) => {
                    self.show(Screen::Address(Address::new(String::new(), None)));
                }
                Some(Wish::Retry) => self.read_list(true),
                Some(Wish::Wifi) => system.open_wifi(),
                None => {}
            },
            Screen::Sheet(_) | Screen::Found(..) => {
                if let Some(act) = self.sheet.touch(touch) {
                    self.act(act, system);
                }
            }
            Screen::Address(page) => {
                if page.touch(touch) {
                    self.search();
                }
            }
            Screen::Searching => {}
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        match event {
            Event::Show => {
                self.visible = true;
                self.installed = installed(&self.folders.installed);
                self.read_list(false);
                if let Screen::Sheet(id) = &self.screen {
                    system.about(id);
                }
            }
            Event::Hide => {
                self.visible = false;
                self.list.release();
                self.sheet.release();
                self.dial.release();
                if let Screen::Address(page) = &mut self.screen {
                    page.release();
                }
            }
            Event::Back => self.leave(),
            Event::Packages(outcome) => self.settle(outcome, system),
            Event::About(about) => {
                self.about = Some(about);
                self.redraw = true;
            }
            Event::Close => {
                self.work = None;
                fetch::clean(&self.folders.own);
            }
            Event::Action
            | Event::Refused
            | Event::Snoozed(_)
            | Event::Play(_)
            | Event::Volume(_) => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let waiting = self.reading.is_some()
            || matches!(self.work, Some(Work::Fetching(..) | Work::Searching(..)));
        let glance = if self.visible { GLANCE } else { HIDDEN };
        let typing = match &self.screen {
            Screen::Address(page) => page.deadline(),
            _ => None,
        };
        let waiting = waiting.then(|| Instant::now() + glance);
        typing.into_iter().chain(waiting).min()
    }

    fn tick(&mut self, system: &mut System) {
        self.receive_list();
        self.follow(system);
        if let Screen::Address(page) = &mut self.screen {
            page.tick();
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full | std::mem::take(&mut self.redraw);
        let mut dial = std::mem::take(&mut self.dial);
        if let Some(view) = self.dial_view() {
            dial.draw(canvas, 0.0, &view, full);
            self.dial = dial;
            return;
        }
        self.dial = dial;
        let mut sheet = std::mem::take(&mut self.sheet);
        let outdated = full || sheet.is_outdated();
        match &self.screen {
            Screen::List => {
                let busy = match &self.work {
                    Some(Work::Fetching(_, entry)) => {
                        Some((entry.id.as_str(), self.progress.as_str()))
                    }
                    Some(Work::Installing(entry)) => Some((entry.id.as_str(), "Installation")),
                    _ => None,
                };
                let view = list::View {
                    listing: &self.listing,
                    installed: &self.installed,
                    busy,
                };
                self.list.draw(canvas, view, full);
            }
            Screen::Sheet(id) if outdated => {
                if let Some(view) = self.sheet_view(id) {
                    sheet.draw(canvas, &view);
                }
            }
            Screen::Found(address, found) if outdated => {
                sheet.draw(canvas, &self.found_view(address, found));
            }
            _ => {}
        }
        self.sheet = sheet;
        if let Screen::Address(page) = &mut self.screen {
            page.draw(canvas, full);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, io, process};

    use appli::{
        canvas::at,
        theme::{Look, Size},
        widgets::Phase,
    };
    use paquet::samples::{self, SVG, tar};

    use super::*;
    use crate::catalogue::tests::invented;

    const CALCULATOR: &str = include_str!("../../calculatrice/icone.svg");
    const WEATHER: &str = include_str!("../../meteo/icone.svg");
    const GAME: &str = r#"<path d="M7 6h10a5 5 0 0 1 5 5v2a5 5 0 0 1-5 5H7a5 5 0 0 1-5-5v-2a5 5 0 0 1 5-5ZM6.5 12h5M9 9.5v5"/><circle cx="16.5" cy="12" r="2.5"/>"#;

    fn apps(version: &'static str) -> Vec<u8> {
        invented(&[
            ("calculatrice", "Calculatrice", version, "jaune", CALCULATOR),
            ("meteo", "Météo", "1.0.0", "bleu", WEATHER),
        ])
        .into_bytes()
    }

    fn package(id: &str, name: &str, icon: &str) -> Vec<u8> {
        let toml = format!("id = \"{id}\"\nnom = \"{name}\"\nversion = \"0.3.0\"\n");
        tar(&[
            (paquet::MANIFEST, toml.as_bytes()),
            (paquet::ICON, icon.as_bytes()),
            (paquet::PROGRAM, &samples::program()),
        ])
    }

    /// Deux applis à installer, dont le téléchargement ne finit pas.
    const FINE: Source = Source {
        list: || Ok(apps("1.0.0")),
        package: |address, receive| {
            if address.contains("demineur") {
                receive(&package("demineur", "Démineur", GAME), None);
                return Ok(());
            }
            if address.contains("impostor") {
                receive(&package("calcul", "Calculatrice", SVG), None);
                return Ok(());
            }
            if address.contains("example") {
                return Err(Trouble::Status(404));
            }
            receive(&[0; 765_432], Some(1_234_567));
            while receive(&[], None) {
                thread::sleep(Duration::from_millis(1));
            }
            Err(Trouble::Stopped)
        },
    };

    struct Bench {
        app: App,
        canvas: Canvas,
        root: PathBuf,
    }

    impl Bench {
        fn new(name: &str, source: Source) -> io::Result<Self> {
            let root = env::temp_dir().join(format!("rustine-{name}-{}", process::id()));
            let folders = Folders {
                own: root.join("a"),
                installed: root.join("b"),
                system: root.join("c"),
                data: root.join("d"),
            };
            for folder in [&folders.own, &folders.installed, &folders.system] {
                fs::create_dir_all(folder)?;
            }
            let app = App::new(source, folders);
            let canvas = Canvas::new(720, 1384).map_err(io::Error::other)?;
            Ok(Self { app, canvas, root })
        }

        fn put(&self, id: &str, name: &str, version: &str, origin: &str) -> io::Result<()> {
            let folder = self.app.folders.installed.join(id);
            let icon = if id == "meteo" { WEATHER } else { CALCULATOR };
            fs::create_dir_all(&folder)?;
            let toml = format!("id = \"{id}\"\nnom = \"{name}\"\nversion = \"{version}\"\n");
            let online = if id == "meteo" {
                "internet = \"oui\""
            } else {
                ""
            };
            fs::write(folder.join(paquet::MANIFEST), toml + online)?;
            fs::write(folder.join(paquet::ICON), icon)?;
            fs::write(folder.join("origine"), origin)
        }

        fn event(&mut self, event: Event) {
            self.app.event(event, &mut System::default());
            self.settle();
        }

        /// Attend les réponses, sauf celle d'un téléchargement sans fin, puis dessine.
        fn settle(&mut self) {
            for _ in 0..2000 {
                self.app.tick(&mut System::default());
                let busy = match &self.app.work {
                    Some(Work::Fetching(fetch, _)) => fetch.progress().0 < 765_432,
                    Some(Work::Searching(..)) => true,
                    _ => self.app.reading.is_some(),
                };
                if !busy {
                    break;
                }
                thread::sleep(Duration::from_millis(1));
            }
            self.app.draw(&mut self.canvas, false);
        }

        fn tap(&mut self, x: f32, y: f32) {
            for phase in [Phase::Down, Phase::Up] {
                let touch = Touch {
                    finger: 0,
                    phase,
                    at: at(x, y),
                };
                self.app.touch(touch, &mut System::default());
                self.app.draw(&mut self.canvas, false);
            }
            self.settle();
        }

        fn looks(&mut self, name: &str) {
            for (day, size, suffix) in [
                (false, Size::Normal, ""),
                (true, Size::Normal, "-jour"),
                (false, Size::Largest, "-grand"),
            ] {
                self.canvas.set_look(Look { day, size });
                self.canvas.clear(appli::theme::BACKGROUND);
                self.app.draw(&mut self.canvas, true);
                if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
                    let file = PathBuf::from(folder).join(format!("magasin-{name}{suffix}.ppm"));
                    assert!(self.canvas.save(&file).is_ok());
                }
            }
            self.canvas.set_look(Look::default());
            self.app.draw(&mut self.canvas, true);
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn an_app_of_the_list_comes_and_goes() -> io::Result<()> {
        let mut bench = Bench::new("liste", FINE)?;
        bench.event(Event::Show);
        bench.looks("liste");
        // L'affiche de la météo, puis « Installer ».
        bench.tap(100.0, 400.0);
        assert_eq!(bench.app.header().title, "Météo");
        bench.looks("fiche");
        bench.tap(180.0, 650.0);
        assert!(matches!(bench.app.work, Some(Work::Asking(_))));
        bench.event(Event::Packages(Outcome::Declined));
        assert!(bench.app.work.is_none());
        bench.tap(180.0, 650.0);
        bench.event(Event::Packages(Outcome::Agreed));
        assert!(bench.app.activity().is_some());
        bench.looks("cadran");
        // Quitter la fiche n'arrête rien.
        bench.event(Event::Back);
        assert!(bench.app.activity().is_some());
        bench.looks("liste-occupee");
        bench.tap(100.0, 400.0);
        // « Annuler » arrête tout de suite.
        bench.tap(180.0, 650.0);
        assert!(bench.app.work.is_none());

        bench.put("meteo", "Météo", "1.0.0", STORE)?;
        bench.event(Event::Show);
        bench.event(Event::About(About {
            files: 12_000,
            access: Access::Allowed,
        }));
        bench.looks("installee");
        bench.tap(90.0, 650.0);
        assert!(matches!(bench.app.work, Some(Work::Removing)));
        fs::remove_dir_all(bench.app.folders.installed.join("meteo"))?;
        fs::create_dir_all(bench.app.folders.data.join("meteo"))?;
        bench.event(Event::Packages(Outcome::Done));
        bench.app.problem = Some(("meteo".to_owned(), Failure::Lost.words()));
        bench.looks("perdue");
        Ok(())
    }

    #[test]
    fn updates_come_first() -> io::Result<()> {
        let source = Source {
            list: || Ok(apps("1.1.0")),
            ..FINE
        };
        let mut bench = Bench::new("maj", source)?;
        bench.put("calculatrice", "Calculatrice", "1.0.0", STORE)?;
        bench.put("meteo", "Météo", "1.0.0", STORE)?;
        bench.put(
            "demineur",
            "Démineur",
            "0.3.0",
            "https://example.org/demineur",
        )?;
        bench.event(Event::Show);
        bench.looks("liste-maj");
        bench.tap(100.0, 100.0);
        bench.looks("maj");
        bench.event(Event::Back);
        bench.app.show(Screen::Sheet("demineur".to_owned()));
        bench.looks("ajoutee");
        // « Chercher une mise à jour ».
        bench.tap(180.0, 440.0);
        assert!(bench.app.is_found());
        Ok(())
    }

    #[test]
    fn a_long_list_keeps_two_posters() -> io::Result<()> {
        let source = Source {
            list: || {
                let app = |id| (id, "Calculatrice", "1", "", CALCULATOR);
                Ok(invented(&["a", "b", "c", "d", "e"].map(app)).into_bytes())
            },
            ..FINE
        };
        let mut bench = Bench::new("longue", source)?;
        bench.event(Event::Show);
        bench.looks("longue");
        Ok(())
    }

    #[test]
    fn says_why_the_list_is_missing() -> io::Result<()> {
        let offline = Source {
            list: || Err(Trouble::Unreachable("essai".to_owned())),
            ..FINE
        };
        let strange = Source {
            list: || Ok(b"<html>".to_vec()),
            ..FINE
        };
        for (name, source) in [("coupure", offline), ("illisible", strange)] {
            let mut bench = Bench::new(name, source)?;
            bench.put("calculatrice", "Calculatrice", "1.0.0", STORE)?;
            bench.put("meteo", "Météo", "1.0.0", STORE)?;
            bench.event(Event::Show);
            bench.looks(name);
            bench.app.source = FINE;
            bench.tap(270.0, if name == "coupure" { 90.0 } else { 110.0 });
            assert!(matches!(bench.app.listing, Listing::Known(_)), "{name}");
        }
        Ok(())
    }

    #[test]
    fn an_address_leads_to_an_app_or_says_why() -> io::Result<()> {
        let mut bench = Bench::new("adresse", FINE)?;
        bench.put("calculatrice", "Calculatrice", "1.0.0", STORE)?;
        bench.event(Event::Show);
        for (typed, problem) in [
            ("http://example.org", "http"),
            ("example.org/rien", "Pas d'appli"),
            ("example.org/impostor", "déjà ce nom"),
        ] {
            let page = Address::new(typed.to_owned(), None);
            bench.app.show(Screen::Address(page));
            bench.settle();
            // « Chercher ».
            bench.tap(180.0, 380.0);
            let Screen::Address(page) = &bench.app.screen else {
                return Err(io::Error::other("pas d'adresse"));
            };
            let found = page.problem.clone().unwrap_or_default();
            assert!(found.contains(problem), "{found}");
            bench.looks(&format!("refus-{}", problem.len()));
        }
        let mut page = Address::new(String::new(), None);
        page.type_keys(b"example.org/demineur");
        bench.app.show(Screen::Address(page));
        bench.looks("adresse");
        bench.tap(180.0, 380.0);
        assert!(bench.app.is_found());
        bench.looks("trouvee");
        bench.tap(270.0, 650.0);
        assert!(matches!(&bench.app.work, Some(Work::Adding(id)) if id == "demineur"));
        bench.event(Event::Packages(Outcome::Declined));
        assert!(bench.app.is_found());
        // « Annuler » efface le paquet et rend l'adresse.
        bench.tap(90.0, 650.0);
        assert!(matches!(&bench.app.screen, Screen::Address(page) if !page.typed().is_empty()));
        assert_eq!(fs::read_dir(&bench.app.folders.own)?.count(), 0);
        Ok(())
    }
}

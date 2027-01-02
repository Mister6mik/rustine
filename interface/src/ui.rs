//! Assemble les écrans, et donne à chacun les touchers et les boutons qui le concernent.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::Clock,
    dialog::{self, Answer, Dialog},
    icons,
    protocol::{
        ALARMS, About, Access, Activity, DEPOT, Header, MESSAGES, Media, Needs, Outcome, STORE,
        Wanted,
    },
    theme, units,
    widgets::{Kind, Phase, Press, Touch},
};
use paquet::Sharing;
use son::{Ear, Sound};

use crate::{
    access::{Right, Rights},
    alarms::{News, Ring},
    alerts::{Alerts, Remedy},
    app::{App, BAR, Order, Place, Request, TOP},
    banner::{Anchor, Banner, Content, Picture, Reply},
    bars, desk,
    display::Display,
    external::External,
    family,
    gesture::{self, Edge, Verdict},
    home::{Choice, Home},
    input::{Button, Event, FINGERS},
    keypad::Keypad,
    launcher,
    lock::{self, Lock},
    log::log,
    mail::Mail,
    motion::{self, Lead, Motion, Way},
    packages::{self, Package},
    phone::{self, Errand, Phone, Stop},
    poster::Arrival,
    preferences::Preferences,
    ringing::{self, Ringing},
    shade::{Shade, Wish, volume_percent},
    store::{self, Change},
    switcher::{self, Recents, Switcher},
    version_page::now,
    watch::{THRIFTY, Watch, alert},
    welcome::{self, Welcome},
};

/// Durée d'appui sur Power avant de proposer l'arrêt.
const LONG_PRESS: Duration = Duration::from_millis(1500);
/// Durée d'appui qui éteint sans rien demander, si le tactile ne répond plus.
const FORCED_STOP: Duration = Duration::from_secs(4);
/// Durée minimale du logo au démarrage.
const LOGO: Duration = Duration::from_millis(1500);
/// Taille de la toile tant que l'écran n'est pas ouvert : celle du Wiko.
const DEFAULT_SIZE: (usize, usize) = (720, 1560);

const CLOSING: &str = "Les applis ouvertes seront fermées.";
const CANCEL: &str = "Annuler";
const RESTART: &str = "Redémarrer";
const TURN_OFF: &str = "Éteindre";

/// Temps entre deux recherches d'applis ajoutées ou retirées.
const REFRESH: Duration = Duration::from_secs(2);

/// L'écran s'assombrit ce temps avant la veille.
const WARNING: Duration = Duration::from_secs(10);
/// Une appli peut retenir la veille jusque-là.
const AWAKE: Duration = Duration::from_secs(600);
/// L'écran verrouillé s'éteint plus vite, et prévient moins longtemps.
const LOCKED: Duration = Duration::from_secs(15);
const LOCKED_WARNING: Duration = Duration::from_secs(5);
/// Le volume reste affiché ce temps.
const LEVEL: Duration = Duration::from_secs(2);
/// Distances à parcourir pour qu'un geste compte : changer d'écran, et déverrouiller.
const ENOUGH: f32 = 60.0;
const UNLOCK: f32 = 120.0;
/// Deux plantages plus rapprochés que cela : relancer ne sert à rien.
const AGAIN: Duration = Duration::from_secs(60);
/// Confirme un geste qui ne se voit pas, et annonce un bandeau, en millisecondes.
const DISCREET: u16 = 30;
const NOTICE: u16 = 60;
/// Distance entre le conseil et le bas de l'écran : il ne cache pas les boutons du bas.
const TIP_BOTTOM: f32 = 96.0;

/// À qui appartient un doigt, décidé quand il se pose.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Dialog,
    /// La flèche ou l'action de l'en-tête.
    Header,
    /// L'accueil, ou l'appli de ce numéro.
    Screen(Option<usize>),
    /// La barre d'état, qui ouvre le volet.
    Bar,
    /// Le volet, l'écran verrouillé ou l'accueil du premier démarrage.
    Cover,
    /// Le bandeau ou le conseil.
    Banner,
    /// Un bord : on ne sait pas encore si c'est un geste.
    Edge(Edge, Instant),
    /// L'écran suit ce doigt.
    Motion,
    /// Plus personne.
    Nobody,
}

/// Ce que fait un mouvement mené jusqu'au bout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    Back,
    Home,
    /// Montrer les applis ouvertes.
    Switch,
    Unlock,
    OpenShade,
    CloseShade,
    /// Montrer toutes les applis.
    Apps,
}

/// Ce qui se voit dans un mouvement, en plus des deux images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Live {
    Nothing,
    /// L'écran d'arrivée est dessous, ou dessus, et l'appli le dessine pendant ce temps.
    /// Vrai s'il est déjà dessiné une fois.
    Beneath(bool),
    Layer(bool),
}

/// Un doigt posé.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Finger {
    target: Target,
    start: Point,
    last: Point,
}

/// Ce que fait une réponse à une question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deed {
    Nothing,
    Stop(Stop),
    Reopen(usize),
    /// Fermer cette appli, après une question si elle perdrait du travail.
    AskToClose(usize),
    /// Ranger l'accueil.
    Arrange,
    /// Mettre cette appli sur l'accueil, ou l'en retirer.
    Place(usize, bool),
    Close(usize),
    /// Donner ce droit à cette appli, ou le lui refuser.
    Access(usize, Right, bool),
    /// Réponse de ce rang à une question du magasin.
    Store(usize),
    /// Revenir à la version d'avant.
    GoBack,
    /// Ouvrir le journal.
    Journal,
}

/// Ce que fait une réponse à une question du magasin.
enum Plan {
    Nothing,
    /// L'appli de la liste est acceptée : elle peut être téléchargée.
    Agree(Wanted),
    Change(Change),
}

/// Ce qui recouvre l'accueil et les applis.
enum Cover {
    Shade(Shade),
    Lock(Lock),
    /// Le code à taper pour ouvrir.
    Code(Keypad),
    Switcher(Switcher),
    Welcome(Welcome),
    /// Une nouvelle version vient de démarrer.
    Arrival(Arrival),
    /// Un réveil sonne : il est dans [`Ui::ringing`], que rien d'autre ne peut retirer.
    Alarm,
}

/// Toute l'interface.
#[expect(clippy::struct_excessive_bools, reason = "états sans lien entre eux")]
pub struct Ui {
    canvas: Canvas,
    display: Option<Display>,
    /// Dernière erreur d'écran, pour ne pas la répéter.
    display_error: String,
    phone: Phone,
    apps: Vec<Box<dyn App>>,
    home: Home,
    recents: Recents,
    /// Appli affichée, ou l'accueil.
    current: Option<usize>,
    /// Question posée, et ce que fait chaque réponse.
    dialog: Option<(Dialog, Vec<Deed>)>,
    cover: Option<Cover>,
    /// Réveil qui sonne, et vrai si l'écran était éteint ou verrouillé avant lui.
    ringing: Option<(Ringing, bool)>,
    /// Il faut taper le code avant de voir autre chose que l'écran verrouillé.
    locked: bool,
    alerts: Alerts,
    watch: Watch,
    mail: Mail,
    /// Identifiant de l'appli qu'on entend.
    heard: Option<String>,
    /// Appli qui écoute le micro, et le fil qui l'écoute pour elle.
    ear: Option<(String, Ear)>,
    /// Changement d'écran en cours, et le doigt qui le mène.
    motion: Option<(Motion, Live)>,
    lead: Option<(Lead, Ending)>,
    /// Bandeau d'une alerte, ou conseil, et vrai s'il est affiché.
    banner: Banner,
    banner_shown: bool,
    /// Le volume reste affiché jusque-là.
    level_until: Option<Instant>,
    /// Dernier geste, pour la mise en veille.
    used_at: Instant,
    /// Derniers plantages, par nom d'appli.
    crashes: Vec<(String, Instant)>,
    /// Élément pressé dans l'en-tête : 0 pour la flèche, 1 pour l'action.
    press: Press,
    /// En-tête affiché, et place de son action.
    header: Header,
    action: Rect,
    /// Ce que fait chaque réponse à la question du magasin, pendant qu'elle est posée.
    plans: Vec<Plan>,
    /// Appli de la liste que l'utilisateur a acceptée, et changement à faire dès que possible.
    agreed: Option<Wanted>,
    due: Option<Change>,
    /// Applis installées lors de la dernière recherche, et prochaine recherche.
    installed: Option<Vec<(PathBuf, Option<SystemTime>)>>,
    refresh_at: Instant,
    /// Vrai si `/data` était ouverte lors de cette recherche.
    listed_open: Option<bool>,
    fingers: [Option<Finger>; FINGERS],
    /// Début de l'appui sur Power, et vrai si l'appui long a déjà agi.
    power: Option<(Instant, bool)>,
    /// Le logo reste affiché jusque-là.
    logo_until: Option<Instant>,
    /// L'arrêt est demandé : plus rien ne répond.
    stopping: bool,
    redraw: bool,
    /// La barre d'état ou l'en-tête est à redessiner.
    top_changed: bool,
    /// Ils sont aux couleurs d'une alarme.
    alarm_shown: bool,
}

impl Ui {
    pub fn new(apps: Vec<Box<dyn App>>, phone: Phone) -> Result<Self, &'static str> {
        let locked = phone.code().is_some();
        Ok(Self {
            canvas: Canvas::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1)?,
            display: None,
            display_error: String::new(),
            phone,
            apps,
            home: Home::default(),
            recents: Recents::default(),
            current: None,
            dialog: None,
            cover: None,
            ringing: None,
            locked,
            alerts: Alerts::default(),
            watch: Watch::default(),
            mail: Mail::default(),
            heard: None,
            ear: None,
            motion: None,
            lead: None,
            banner: Banner::default(),
            banner_shown: false,
            level_until: None,
            used_at: Instant::now(),
            crashes: Vec::new(),
            press: Press::default(),
            header: Header::default(),
            action: Rect::default(),
            plans: Vec::new(),
            agreed: None,
            due: None,
            installed: None,
            refresh_at: Instant::now(),
            listed_open: None,
            fingers: [None; FINGERS],
            power: None,
            logo_until: None,
            stopping: false,
            redraw: true,
            top_changed: false,
            alarm_shown: false,
        })
    }

    /// Montre le logo un instant.
    pub fn splash(&mut self) {
        self.open_display();
        self.logo();
        self.show();
        self.logo_until = Some(Instant::now() + LOGO);
    }

    /// Les applis, pour surveiller leurs programmes.
    pub fn apps(&self) -> &[Box<dyn App>] {
        &self.apps
    }

    /// Ajoute les applis livrées avec Rustine, avant les écrans du système.
    pub fn add_system_apps(&mut self) {
        let mut apps = self.externals(packages::list(Path::new(packages::SYSTEM)));
        apps.append(&mut self.apps);
        self.apps = apps;
    }

    fn externals(&self, packages: Vec<Package>) -> Vec<Box<dyn App>> {
        let size = self.canvas.size();
        let look = self.canvas.look();
        let external = |package| Box::new(External::new(package, size, look)) as Box<dyn App>;
        packages.into_iter().map(external).collect()
    }

    /// Installe les paquets posés dans `/data/applis`, et suit les ajouts et les retraits.
    ///
    /// Seulement sur l'accueil : le numéro de l'appli affichée ne doit pas changer.
    fn refresh_apps(&mut self, folder: &Path) {
        let open = self.phone.is_open();
        let early = self.refresh_at > Instant::now() && self.listed_open == Some(open);
        if self.current.is_some() || self.dialog.is_some() || early {
            return;
        }
        self.refresh_at = Instant::now() + REFRESH;
        for name in packages::install_waiting(folder) {
            let key = format!("paquet {name}");
            self.tell(
                &key,
                icons::ALERT,
                &name,
                "Paquet refusé, détail au journal",
            );
        }
        self.reload_apps(folder, true);
        self.listed_open = Some(open);
    }

    /// Relit les applis installées, si leur dossier a changé. Les numéros des applis changent :
    /// celle qui est affichée le reste. `tell` ajoute une alerte pour chaque nouvelle.
    fn reload_apps(&mut self, folder: &Path, tell: bool) {
        let stamp = packages::stamp(folder);
        if self.installed.as_ref() == Some(&stamp) {
            return;
        }
        let shown = self.current.and_then(|index| self.apps.get(index));
        let shown = shown.map(|app| app.name().to_owned());
        // Au démarrage, les applis déjà là ne sont pas des nouvelles.
        let first = self.installed.replace(stamp).is_none();
        let mut found = packages::list(folder);
        // Une appli installée remplace celle du système qui a le même identifiant.
        self.apps.retain(|app| {
            app.package().is_none_or(|old| {
                if let Some(index) = found.iter().position(|new| new == old) {
                    found.remove(index);
                    return true;
                }
                let replaced = found.iter().any(|new| new.id == old.id);
                old.is_system() && !replaced
            })
        });
        if !first && tell {
            for package in &found {
                let key = format!("appli {}", package.id);
                self.tell(&key, package.icon.clone(), &package.name, "Appli installée");
            }
        }
        let mut added = self.externals(found);
        self.apps.append(&mut added);
        // Une appli du système revient si son remplaçant est retiré.
        let system = packages::list(Path::new(packages::SYSTEM));
        let missing = system.into_iter().filter(|package| {
            let mut packages = self.apps.iter().filter_map(|app| app.package());
            !packages.any(|known| known.id == package.id)
        });
        let mut missing = self.externals(missing.collect());
        self.apps.append(&mut missing);
        self.share_access();
        self.fingers = [None; FINGERS];
        self.home = Home::default();
        self.current = shown.and_then(|name| self.apps.iter().position(|app| app.name() == name));
        self.follow_desk();
        self.redraw = true;
    }

    /// Dit à l'accueil quelles applis sont là. Il ne range celles qu'il ne connaît pas que
    /// lorsque leur liste est complète.
    fn follow_desk(&mut self) {
        let ready = self.listed_open == Some(self.phone.is_open());
        self.phone.desk.follow(desk::entries(&self.apps), ready);
    }

    /// Lit ce que les programmes des applis ont produit, et fait ce qu'elles demandent.
    pub fn read_apps(&mut self) {
        for app in &mut self.apps {
            app.read();
        }
        self.serve_requests();
    }

    fn serve_requests(&mut self) {
        for index in 0..self.apps.len() {
            let requests = self.apps.get_mut(index).map(|app| app.take_requests());
            for request in requests.unwrap_or_default() {
                match request {
                    Request::Vibrate(time) => self.phone.vibrate(time),
                    Request::Ring => self.phone.play(Sound::Ring),
                    Request::Home if self.current == Some(index) => self.show_screen(None),
                    Request::Sheet(app) if self.current == Some(index) => self.show_sheet(app),
                    Request::Forward => self.bring_forward(index),
                    Request::Crashed(busy) => self.crashed(index, busy),
                    Request::Access(right, reason) => self.ask_access(index, right, &reason),
                    Request::Store(order) => self.serve_store(index, order),
                    Request::Alarms(_) | Request::Unsnooze if !self.keeps_alarms(index) => {
                        log("seul le Reveil de Rustine peut sonner");
                    }
                    Request::Alarms(alarms) => {
                        self.phone.alarms.set(alarms, now());
                        self.tell_snooze(index);
                    }
                    Request::Volume(volume, kept) if self.current == Some(index) => {
                        self.phone.set_volume(volume);
                        if kept {
                            self.phone.keep_volume();
                        }
                    }
                    Request::Home | Request::Sheet(_) | Request::Volume(..) => {}
                    Request::Rewire => self.rewire(index),
                    Request::Unsnooze => {
                        self.phone.alarms.forget_snooze();
                        self.tell_snooze(index);
                    }
                }
            }
        }
    }

    /// Écoute l'appli qui joue. Une seule à la fois : la dernière venue.
    fn follow_media(&mut self) {
        let volume = self.phone.preferences().volume;
        if let Some(app) = self.shown_app() {
            app.set_volume(volume);
        }
        let plays = |app: &dyn App| app.media() == Media::Playing;
        let heard = self.heard.clone();
        let is_heard = |app: &dyn App| heard.as_deref() == app.package().map(|p| p.id.as_str());
        let mut players = self.apps.iter().filter(|app| plays(app.as_ref()));
        let newest = players.find(|app| !is_heard(app.as_ref()));
        if let Some(app) = newest {
            self.heard = app.package().map(|package| package.id.clone());
            log(&format!("{} joue", app.name()));
            self.phone.listen(app.sound());
            for app in self.apps.iter_mut().filter(|app| is_heard(app.as_ref())) {
                app.set_playing(false);
            }
        } else if heard.is_some() {
            let mut apps = self.apps.iter().map(AsRef::as_ref);
            if !apps.any(|app| plays(app) && is_heard(app)) {
                log("plus rien ne joue");
                self.heard = None;
                self.phone.listen(None);
            }
        }
    }

    /// Ouvre le micro à l'appli qui le demande. Une seule à la fois : la première venue.
    fn follow_voice(&mut self) {
        let id = |app: &dyn App| app.package().map(|package| package.id.clone());
        if let Some((holder, ear)) = &self.ear {
            let over = ear.is_over();
            let mut apps = self.apps.iter_mut();
            let app = apps.find(|app| id(app.as_ref()).as_ref() == Some(holder) && app.listens());
            if over || app.is_none() {
                if let Some(app) = app {
                    app.deafen();
                }
                log(&format!("{holder} n'ecoute plus"));
                self.ear = None;
            }
        }
        for app in self.apps.iter_mut().filter(|app| app.listens()) {
            let Some(id) = id(app.as_ref()) else {
                continue;
            };
            if let Some((holder, _)) = &self.ear {
                if *holder != id {
                    app.deafen();
                }
                continue;
            }
            let ear = app.voice().map(|voice| Ear::start(voice, log));
            match ear {
                Some(Ok(ear)) => {
                    log(&format!("{id} ecoute le micro"));
                    self.ear = Some((id, ear));
                }
                Some(Err(e)) => {
                    log(&format!("micro : {e}"));
                    app.deafen();
                }
                None => app.deafen(),
            }
        }
        if self.phone.set_listening(self.ear.is_some()) {
            self.top_changed = true;
            // L'écran verrouillé dit aussi qui écoute.
            self.redraw |= matches!(self.cover, Some(Cover::Lock(_)));
        }
    }

    /// Change le branchement du micro. L'écoute en cours reprend par le nouveau.
    fn rewire(&mut self, index: usize) {
        let app = self.apps.get(index).and_then(|app| app.package());
        let Some(package) = app else {
            return;
        };
        if self.phone.grants(Right::Microphone).access(&package.id) != Access::Allowed {
            return;
        }
        match son::try_next() {
            Ok(name) => log(&format!("micro, branchement suivant : {name}")),
            Err(e) => log(&format!("micro : {e}")),
        }
        self.ear.take_if(|(holder, _)| *holder == package.id);
    }

    /// Vrai pour l'appli Réveil livrée avec Rustine.
    fn keeps_alarms(&self, index: usize) -> bool {
        let app = self.apps.get(index).and_then(|app| app.package());
        app.is_some_and(|package| package.is_system() && package.id == ALARMS)
    }

    fn tell_snooze(&mut self, index: usize) {
        let at = self.phone.alarms.snoozed();
        if let Some(app) = self.apps.get_mut(index) {
            app.snoozed(at);
        }
    }

    /// Fait sonner les réveils. À appeler au moins chaque seconde.
    fn follow_alarms(&mut self) {
        if self.stopping || self.logo_until.is_some() {
            return;
        }
        if self.ringing.is_none() {
            match self.phone.alarms.look(now()) {
                Some(News::Ring(ring)) => self.start_ringing(ring),
                Some(News::Missed(at)) => {
                    let hour = Clock::at(at).time();
                    log(&format!("reveil de {hour} manque"));
                    let detail = format!("{hour}, le téléphone était éteint");
                    self.tell("reveil", self.alarm_icon(), "Réveil manqué", &detail);
                }
                None => {}
            }
        }
        let Some((ringing, _)) = &mut self.ringing else {
            return;
        };
        let now = Instant::now();
        if ringing.is_ignored(now) {
            self.end_ringing(None);
            return;
        }
        if let Some((volume, vibration)) = ringing.beat(now, self.phone.preferences().volume) {
            self.phone.play_at(Sound::Ring, volume);
            self.phone.throb(vibration);
        }
        // Une appli qui demande l'accueil, par exemple, a pu le découvrir.
        if !matches!(self.cover, Some(Cover::Alarm)) {
            self.show_ringing();
        }
    }

    fn start_ringing(&mut self, ring: Ring) {
        log(&format!("reveil de {}", Clock::at(ring.wanted).time()));
        let locked = matches!(self.cover, Some(Cover::Lock(_) | Cover::Code(_)));
        let before = locked || self.phone.is_asleep();
        self.ringing = Some((Ringing::new(ring), before));
        self.show_ringing();
        self.phone.flash();
    }

    fn show_ringing(&mut self) {
        self.cut_motion();
        self.dialog = None;
        if self.cover.replace(Cover::Alarm).is_none()
            && !self.phone.is_asleep()
            && let Some(app) = self.shown_app()
        {
            app.sleep();
        }
        // Un doigt déjà posé visait autre chose.
        for finger in self.fingers.iter_mut().flatten() {
            finger.target = Target::Nobody;
        }
        self.home.release();
        self.redraw = true;
        if self.phone.is_asleep() {
            self.draw();
            self.phone.wake();
        }
    }

    /// Le réveil se tait. Sans réponse, il insiste plus tard, ou abandonne.
    fn end_ringing(&mut self, answer: Option<ringing::Answer>) {
        let Some((ringing, locked)) = self.ringing.take() else {
            return;
        };
        let ring = ringing.ring;
        let alarms = &mut self.phone.alarms;
        match answer {
            Some(ringing::Answer::Stop) => {
                log("reveil arrete");
                alarms.stop(now());
            }
            Some(ringing::Answer::Snooze) => {
                log("reveil repousse");
                alarms.snooze(ring, now());
            }
            None => {
                log("reveil sans reponse");
                if !alarms.ignore(ring, now()) {
                    let hour = Clock::at(ring.wanted).time();
                    let detail = format!("{hour}, resté sans réponse");
                    self.tell("reveil", self.alarm_icon(), "Réveil", &detail);
                }
            }
        }
        self.phone.stop_signal();
        self.cover = None;
        if !locked {
            self.uncover();
        } else if answer == Some(ringing::Answer::Stop) {
            self.cover = Some(Cover::Lock(Lock::default()));
            self.redraw = true;
        } else {
            self.fall_asleep();
        }
        // Un minuteur a pu finir pendant ce temps.
        let waiting =
            |app: &dyn App| app.needs().alarm && app.package().is_some_and(Package::is_system);
        if let Some(index) = self.apps.iter().position(|app| waiting(app.as_ref())) {
            self.bring_forward(index);
        }
    }

    fn alarm_icon(&self) -> icons::Icon {
        let app = self.place_of(ALARMS).and_then(|index| self.apps.get(index));
        app.map_or(icons::ALERT, |app| app.icon())
    }

    /// Le prochain réveil, s'il sonne dans moins d'un jour.
    fn coming_alarm(&self) -> Option<Ring> {
        let ring = self.phone.alarms.next()?;
        (ring.at - now() < 86_400).then_some(ring)
    }

    /// Ce qu'un arrêt fait perdre.
    fn stop_loss(&self) -> String {
        self.coming_alarm().map_or_else(
            || CLOSING.to_owned(),
            |ring| {
                let hour = Clock::at(ring.at).time();
                format!("{CLOSING} Éteint, le téléphone ne sonnera pas à {hour}.")
            },
        )
    }

    /// Une appli veut un droit. On ne pose la question qu'une fois, et seulement quand elle est
    /// affichée : sinon, on ne saurait pas de quoi il s'agit.
    fn ask_access(&mut self, index: usize, right: Right, reason: &str) {
        let Some(app) = self.apps.get_mut(index) else {
            return;
        };
        let Some(package) = app.package() else {
            return;
        };
        // Son paquet ne le dit pas : le magasin a pu promettre qu'elle ne le ferait jamais.
        let announced = match right {
            Right::Internet => package.internet,
            Right::Files => package.files != Sharing::Nothing,
            Right::Microphone => package.microphone,
        };
        if !announced || self.phone.grants(right).access(&package.id) != Access::Unknown {
            app.refuse(right);
            return;
        }
        let covered = self.cover.is_some() || self.dialog.is_some() || self.phone.is_asleep();
        if self.current != Some(index) || covered || self.stopping {
            return;
        }
        let wish = match right {
            Right::Internet => "aller sur internet",
            Right::Files => "lire les fichiers reçus",
            Right::Microphone => "écouter le micro",
        };
        let question = format!("{} veut {wish}", app.name());
        // La raison vient de l'appli, et reste courte pour que les réponses se voient.
        let reason: String = reason
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();
        let detail = format!("{reason} Tu pourras changer d'avis dans les Réglages.");
        // Aucune des deux réponses n'est mise en avant.
        let answers = [Answer::new("Refuser"), Answer::new("Autoriser")];
        let deeds = [false, true].map(|allowed| Deed::Access(index, right, allowed));
        self.pose(Dialog::new(&question, detail.trim(), answers), deeds.into());
    }

    fn grant_access(&mut self, index: usize, right: Right, allowed: bool) {
        let app = self.apps.get(index);
        let known = app.and_then(|app| Some((app.package()?.id.clone(), app.name().to_owned())));
        if let Some((id, name)) = known {
            self.phone.grant(right, &id, &name, allowed);
            self.share_access();
        }
    }

    /// Dit à chaque appli ce qu'elle peut faire.
    fn share_access(&mut self) {
        for app in &mut self.apps {
            if let Some(package) = app.package() {
                // Le réseau est leur seul travail : la question n'apprendrait rien.
                let trusted = package.is_system() && [STORE, DEPOT].contains(&&*package.id);
                let access = |announced: bool, right| match (announced, trusted) {
                    (false, _) => Access::Unknown,
                    (true, true) => Access::Allowed,
                    (true, false) => self.phone.grants(right).access(&package.id),
                };
                let rights = Rights {
                    internet: access(package.internet, Right::Internet),
                    files: access(package.files != Sharing::Nothing, Right::Files),
                    microphone: access(package.microphone, Right::Microphone),
                    writes: trusted && package.files == Sharing::Write,
                    messages: package.is_system() && package.id == MESSAGES,
                };
                app.set_access(rights);
            }
        }
    }

    /// Fait ce que demande le magasin. Les autres applis n'en ont pas le droit.
    fn serve_store(&mut self, index: usize, order: Order) {
        let store = self.apps.get(index).and_then(|app| app.package());
        let store = store.is_some_and(|package| package.is_system() && package.id == STORE);
        // Toute appli peut mener là où l'utilisateur lui rend service.
        let open_to_all = match &order {
            Order::Wifi => true,
            Order::Open(id) => id == DEPOT,
            _ => false,
        };
        if !store && !open_to_all {
            log("seul le magasin gere les applis");
            return;
        }
        let covered = self.cover.is_some() || self.dialog.is_some() || self.phone.is_asleep();
        let visible = self.current == Some(index) && !covered && !self.stopping;
        let data = Path::new(packages::DATA);
        match order {
            Order::About(id) => {
                let about = About {
                    files: if paquet::is_valid_id(&id) {
                        packages::weight(&id, data)
                    } else {
                        0
                    },
                    access: self.phone.grants(Right::Internet).access(&id),
                };
                if let Some(app) = self.apps.get_mut(index) {
                    app.describe(about);
                }
            }
            Order::Open(id) if visible => {
                if let Some(found) = self.place_of(&id) {
                    self.show_screen(Some(found));
                }
            }
            Order::Wifi if visible => self.open_settings(Some(Place::Wifi)),
            Order::Open(_) | Order::Wifi => {}
            Order::Ask(_) | Order::Remove(_) if !visible => self.answer_store(Outcome::Declined),
            Order::Ask(wanted) if self.is_built_in(&wanted.name) => {
                self.refuse_store("ce nom est celui d'un ecran de Rustine");
            }
            Order::Ask(wanted) => {
                let known = self.apps.iter().filter_map(|app| app.package());
                match store::ask(&wanted, known) {
                    Ok(Some(dialog)) => {
                        self.pose_plans(dialog, vec![Plan::Nothing, Plan::Agree(wanted)]);
                    }
                    Ok(None) => self.carry_out(Plan::Agree(wanted)),
                    Err(reason) => self.refuse_store(reason),
                }
            }
            Order::Remove(id) => {
                let known = self.apps.iter().filter_map(|app| app.package());
                match store::remove(&id, packages::weight(&id, data), known) {
                    Ok((dialog, changes)) => {
                        let plan =
                            |change: Option<Change>| change.map_or(Plan::Nothing, Plan::Change);
                        self.pose_plans(dialog, changes.into_iter().map(plan).collect());
                    }
                    Err(reason) => self.refuse_store(reason),
                }
            }
            Order::Install(origin) => self.receive_package(origin, visible),
        }
    }

    /// Le magasin a téléchargé un paquet.
    fn receive_package(&mut self, origin: String, visible: bool) {
        let agreed = self.agreed.take();
        if !packages::data_is_mounted() {
            self.refuse_store("pas de stockage");
            return;
        }
        let found = packages::data_folder(STORE)
            .and_then(|(folder, _)| packages::downloaded(&folder))
            .map_err(|e| e.to_string());
        let known = self.apps.iter().filter_map(|app| app.package());
        let prepared = found.and_then(|found| {
            if self.is_built_in(&found.manifest.name) {
                return Err("ce nom est celui d'un ecran de Rustine".to_owned());
            }
            store::install(found, origin, agreed.as_ref(), known).map_err(str::to_owned)
        });
        match prepared {
            Ok((change, None)) => self.carry_out(Plan::Change(change)),
            Ok((change, Some(dialog))) if visible => {
                self.pose_plans(dialog, vec![Plan::Nothing, Plan::Change(change)]);
            }
            Ok(_) => self.answer_store(Outcome::Declined),
            Err(reason) => self.refuse_store(&reason),
        }
    }

    fn pose_plans(&mut self, dialog: Dialog, plans: Vec<Plan>) {
        let deeds = (0..plans.len()).map(Deed::Store).collect();
        self.plans = plans;
        self.pose(dialog, deeds);
    }

    fn carry_out(&mut self, plan: Plan) {
        match plan {
            Plan::Nothing => self.answer_store(Outcome::Declined),
            Plan::Agree(wanted) => {
                self.agreed = Some(wanted);
                self.answer_store(Outcome::Agreed);
            }
            Plan::Change(change) => self.due = Some(change),
        }
    }

    fn refuse_store(&mut self, reason: &str) {
        log(&format!("magasin : {reason}"));
        self.answer_store(Outcome::Failed);
    }

    fn answer_store(&mut self, outcome: Outcome) {
        if let Some(index) = self.store_index()
            && let Some(app) = self.apps.get_mut(index)
        {
            app.packages_changed(outcome);
        }
    }

    /// Numéro de l'appli qui a cet identifiant.
    fn place_of(&self, id: &str) -> Option<usize> {
        let named = |package: &Package| package.id == id;
        (self.apps.iter()).position(|app| app.package().is_some_and(named))
    }

    /// Vrai pour les Réglages, le Terminal et les autres, qui n'ont pas de paquet.
    fn is_built_in(&self, name: &str) -> bool {
        self.built_in(name).is_some()
    }

    fn store_index(&self) -> Option<usize> {
        let is_store = |p: &Package| p.is_system() && p.id == STORE;
        (self.apps.iter()).position(|app| app.package().is_some_and(is_store))
    }

    /// Installe ou retire l'appli prévue. Les numéros des applis changent : on attend qu'aucun
    /// geste, aucune question et aucune liste d'applis ne s'en serve.
    fn change_apps(&mut self) {
        // L'écran verrouillé ou une alarme a pu chasser la question : c'est un non.
        let posed = |(_, deeds): &(Dialog, Vec<Deed>)| {
            deeds.iter().any(|deed| matches!(deed, Deed::Store(_)))
        };
        if !self.plans.is_empty() && !self.dialog.as_ref().is_some_and(posed) {
            self.plans.clear();
            self.answer_store(Outcome::Declined);
        }
        let calm = self.dialog.is_none()
            && self.ringing.is_none()
            && self.motion.is_none()
            && !matches!(self.cover, Some(Cover::Switcher(_)))
            && self.fingers.iter().all(Option::is_none);
        let Some(change) = self.due.take_if(|_| calm) else {
            return;
        };
        let (id, name) = change.target();
        let store = self.store_index();
        let watched = self.current.is_some() && self.current == store && !self.phone.is_asleep();
        let old = self.place_of(id);
        let shown = old.is_some() && old == self.current;
        if let Some(index) = old {
            // Elle a enregistré son travail en se cachant. La lâcher arrête son programme.
            if shown {
                self.show_screen(None);
            }
            let app = self.apps.remove(index);
            self.recents.forget(app.name());
            self.current = self
                .current
                .map(|current| current - usize::from(current > index));
        }
        let folder = Path::new(packages::INSTALLED);
        let done = change.apply(folder, Path::new(packages::DATA));
        let outcome = match &done {
            Ok(forgets) => {
                log(&format!("magasin : {id} change"));
                if *forgets {
                    self.phone.forget_grant(id);
                }
                Outcome::Done
            }
            Err(e) => {
                log(&format!("magasin : {id} : {e}"));
                Outcome::Failed
            }
        };
        self.installed.get_or_insert_default().clear();
        self.reload_apps(folder, false);
        let new = self.place_of(id);
        if new.is_none() {
            self.phone.desk.forget(id);
        }
        if shown && new.is_some() {
            self.show_screen(new);
        }
        // Le magasin montre la fin lui-même, s'il est encore à l'écran.
        if let Some(app) = new
            .and_then(|index| self.apps.get(index))
            .filter(|_| !watched)
        {
            let (icon, detail) = (
                app.icon(),
                match outcome {
                    Outcome::Done => "Appli installée",
                    _ => "Installation impossible",
                },
            );
            self.tell(&format!("appli {id}"), icon, name, detail);
        }
        self.answer_store(outcome);
    }

    fn bring_forward(&mut self, index: usize) {
        // Un réveil passe avant : elle reviendra quand il se taira.
        if self.stopping || self.logo_until.is_some() || self.ringing.is_some() {
            return;
        }
        self.cut_motion();
        self.dialog = None;
        self.cover = None;
        self.used_at = Instant::now();
        if self.current == Some(index) {
            self.redraw = true;
            if let Some(app) = self.apps.get_mut(index) {
                app.wake();
            }
        } else {
            self.show_screen(Some(index));
        }
        self.keep_locked();
        if self.phone.is_asleep() {
            self.redraw = true;
            self.draw();
            self.phone.wake();
        }
        self.phone.flash();
    }

    /// Une alerte discrète : elle attend dans le volet.
    fn tell(&mut self, key: &str, icon: icons::Icon, title: &str, detail: &str) {
        let alert = alert(&self.phone, key, icon, title, detail.to_owned());
        self.alerts.add(alert);
        self.top_changed = true;
    }

    /// Une appli s'est arrêtée toute seule.
    fn crashed(&mut self, index: usize, busy: bool) {
        let Some(app) = self.apps.get(index) else {
            return;
        };
        let (name, icon) = (app.name().to_owned(), app.icon());
        let kept = app.kept();
        self.recents.forget(&name);
        self.crashes.retain(|(_, when)| when.elapsed() < AGAIN);
        let again = self.crashes.iter().any(|(known, _)| *known == name);
        self.crashes.push((name.clone(), Instant::now()));

        let shown = self.current == Some(index);
        let visible = shown && self.cover.is_none() && !self.phone.is_asleep();
        if shown {
            self.cut_motion();
            self.current = None;
            self.redraw = true;
        }
        if !visible {
            let relaunched = busy && !again;
            if relaunched && let Some(app) = self.apps.get_mut(index) {
                app.relaunch();
            }
            let detail = if relaunched {
                "L'appli s'est arrêtée, puis relancée"
            } else {
                "L'appli s'est arrêtée"
            };
            self.tell(&format!("arret {name}"), icon, &name, detail);
            return;
        }
        let question = format!("L'appli {name} s'est arrêtée");
        let journal = if again {
            "C'est la deuxième fois. Le détail est dans le journal."
        } else {
            "Le détail est dans le journal."
        };
        let detail = if kept.is_empty() {
            journal.to_owned()
        } else {
            format!("{kept} {journal}")
        };
        let mut answers = vec![Answer::new("Accueil")];
        let mut deeds = vec![Deed::Nothing];
        if !again {
            answers.push(Answer::new("Relancer").kind(Kind::Main));
            deeds.push(Deed::Reopen(index));
        }
        self.pose(Dialog::new(&question, &detail, answers), deeds);
    }

    /// Ce qu'on peut faire d'une appli gardée sous le doigt.
    fn show_sheet(&mut self, index: usize) {
        let desk = &self.phone.desk;
        let Some(entry) = desk.of(index) else {
            return;
        };
        let placed = desk.is_placed(&entry.key);
        let (mut answers, mut deeds) = (Vec::new(), Vec::new());
        if entry.running {
            answers.push(Answer::new("Fermer l'appli").icon(icons::CLOSE));
            deeds.push(Deed::AskToClose(index));
        }
        answers.push(Answer::new("Ranger l'accueil").icon(icons::GRID));
        deeds.push(Deed::Arrange);
        if placed {
            answers.push(Answer::new("Retirer de l'accueil"));
            deeds.push(Deed::Place(index, false));
        } else if !desk.is_full() {
            answers.push(Answer::new("Mettre sur l'accueil").icon(icons::ADD));
            deeds.push(Deed::Place(index, true));
        }
        answers.push(Answer::new(CANCEL));
        deeds.push(Deed::Nothing);
        let detail = if entry.running {
            "Ouverte en ce moment."
        } else {
            ""
        };
        let dialog = Dialog::new(&entry.name, detail, answers).picture(dialog::Picture {
            icon: entry.icon.clone(),
            paper: entry.family.paper(),
            ink: family::INK,
            dot: entry.running,
        });
        self.phone.vibrate(DISCREET);
        self.pose(dialog, deeds);
    }

    /// Toutes les applis.
    fn launcher(&self) -> Option<usize> {
        self.built_in(launcher::NAME)
    }

    fn built_in(&self, name: &str) -> Option<usize> {
        let same = |app: &dyn App| app.package().is_none() && app.name() == name;
        self.apps.iter().position(|app| same(app.as_ref()))
    }

    /// Ferme une appli depuis sa tuile, après une question si du travail serait perdu.
    fn ask_to_close(&mut self, index: usize) {
        let Some(app) = self.apps.get(index) else {
            return;
        };
        self.phone.vibrate(DISCREET);
        let loss = app.activity().map(|activity| activity.loss);
        let Some(loss) = loss.filter(|loss| !loss.is_empty()) else {
            self.close_for_good(index);
            return;
        };
        let question = format!("Fermer {} ?", app.name());
        let close = Answer::new("Fermer").kind(Kind::Danger).icon(icons::ALERT);
        let dialog = Dialog::new(&question, &loss, [Answer::new(CANCEL), close]);
        self.pose(dialog, vec![Deed::Nothing, Deed::Close(index)]);
    }

    fn close_for_good(&mut self, index: usize) {
        if let Some(app) = self.apps.get_mut(index) {
            log(&format!("ferme {}", app.name()));
            self.recents.forget(app.name());
            app.quit();
            self.redraw |= matches!(self.cover, Some(Cover::Switcher(_)));
        }
    }

    /// Temps restant avant la prochaine action prévue, au plus `idle`.
    pub fn timeout(&self, idle: Duration) -> Duration {
        let power = self.power.map(|(since, long)| {
            let limit = if long { FORCED_STOP } else { LONG_PRESS };
            since + limit
        });
        let apps = self.apps.iter().filter_map(|app| app.deadline());
        let edges = self.fingers.iter().flatten().filter_map(|finger| {
            let Target::Edge(_, since) = finger.target else {
                return None;
            };
            Some(since + gesture::PATIENCE)
        });
        let held = match &self.cover {
            None if self.current.is_none() => self.home.deadline(),
            Some(Cover::Lock(lock)) => lock.deadline(),
            _ => None,
        };
        let now = Instant::now();
        let moving = self.motion.as_ref().is_some_and(|(m, _)| m.is_settling());
        let idle = if moving {
            idle.min(motion::FRAME)
        } else {
            idle
        };
        apps.chain(power)
            .chain(self.logo_until)
            .chain(self.level_until)
            .chain(edges)
            .chain(held)
            .chain(self.pause())
            .chain(self.phone.updates.deadline())
            .chain(self.ringing.as_ref().map(|(ringing, _)| ringing.deadline()))
            .chain(self.due.as_ref().map(|_| now + motion::FRAME))
            .map(|when| when.saturating_duration_since(now))
            .fold(idle, Duration::min)
    }

    /// À appeler après chaque attente : heure, répétitions et appui long.
    pub fn tick(&mut self) {
        let known = self.phone.code().is_some();
        self.top_changed |= self.phone.update();
        // `/data` vient de s'ouvrir, et un code y est gardé.
        self.locked |= !known && self.phone.code().is_some();
        let unread = self.alerts.unread();
        let reading = self.reads_messages();
        let news = self.mail.look(&self.phone, &mut self.alerts, reading);
        if news && self.phone.is_asleep() {
            self.phone.vibrate(NOTICE);
            self.phone.play(Sound::Notice);
        }
        if (self.watch.look(&self.phone, &mut self.alerts) || news) && !self.phone.is_asleep() {
            self.phone.vibrate(NOTICE);
            self.phone.play(Sound::Notice);
        }
        self.announce_version();
        self.top_changed |= unread != self.alerts.unread();
        for app in &mut self.apps {
            app.tick();
        }
        self.serve_requests();
        self.follow_media();
        self.follow_voice();
        self.change_apps();
        self.refresh_apps(Path::new(packages::INSTALLED));
        self.follow_desk();
        self.share_access();
        if self.logo_until.is_some_and(|until| until <= Instant::now()) {
            self.logo_until = None;
            self.redraw = true;
            self.used_at = Instant::now();
        }
        if self
            .level_until
            .is_some_and(|until| until <= Instant::now())
        {
            self.level_until = None;
            // Hors d'une appli, la bande n'a pas d'en-tête à retrouver.
            self.redraw |= self.current.is_none() || self.cover.is_some();
            self.top_changed = true;
        }
        self.follow_held_fingers();
        self.follow_alarms();
        self.keep_locked();
        self.rest();
        let Some((since, long)) = &mut self.power else {
            return;
        };
        if since.elapsed() >= FORCED_STOP {
            self.power = None;
            self.stop(Stop::PowerOff);
        } else if since.elapsed() >= LONG_PRESS && !*long {
            *long = true;
            log("appui long sur Power");
            self.phone.wake();
            self.ask_how_to_stop();
        }
    }

    /// Vrai si l'appli Messages est sous les yeux.
    fn reads_messages(&self) -> bool {
        let app = self.current.and_then(|index| self.apps.get(index));
        let messages = app.and_then(|app| app.package());
        messages.is_some_and(|package| package.is_system() && package.id == MESSAGES)
            && self.cover.is_none()
            && !self.phone.is_asleep()
    }

    /// Moment où le doigt qui ramène à l'accueil demandera les applis ouvertes, s'il reste
    /// immobile.
    fn pause(&self) -> Option<Instant> {
        let (lead, ending) = self.lead.as_ref()?;
        (*ending == Ending::Home && self.current.is_some())
            .then(|| lead.pause())
            .flatten()
    }

    /// Doigts immobiles : ils ferment une appli, ouvrent l'écran ou tiennent une touche.
    fn follow_held_fingers(&mut self) {
        if self.phone.is_asleep() || self.logo_until.is_some() {
            return;
        }
        for finger in 0..FINGERS {
            if let Some(Some(held)) = self.fingers.get(finger).copied()
                && let Target::Edge(_, since) = held.target
                && since.elapsed() >= gesture::PATIENCE
                && (held.last.x - held.start.x).hypot(held.last.y - held.start.y) < 12.0
            {
                self.cede(finger);
            }
        }
        if self.pause().is_some_and(|when| when <= Instant::now()) {
            self.offer_switcher();
        }
        if self.dialog.is_some() {
            return;
        }
        match &self.cover {
            Some(Cover::Lock(lock)) => {
                if lock.deadline().is_some_and(|when| when <= Instant::now()) {
                    self.phone.vibrate(DISCREET);
                    self.glide(Ending::Unlock);
                }
            }
            None if self.current.is_none() => {
                if let Some(Choice::Sheet(index)) = self.home.tick() {
                    self.show_sheet(index);
                }
            }
            _ => {}
        }
    }

    /// Tant que le code n'est pas tapé, rien ne reste découvert, sauf une alarme.
    fn keep_locked(&mut self) {
        let covered = matches!(
            self.cover,
            Some(Cover::Lock(_) | Cover::Code(_) | Cover::Alarm)
        );
        if !self.locked || covered || self.logo_until.is_some() {
            return;
        }
        // N'importe quelle appli peut dire qu'elle sonne : on ne croit que celles de Rustine.
        let app = self.current.and_then(|index| self.apps.get(index));
        let trusted = app
            .and_then(|app| app.package())
            .is_some_and(Package::is_system);
        if self.cover.is_none() && self.needs().alarm && trusted {
            return;
        }
        self.cut_motion();
        if let Some(app) = self.shown_app() {
            app.sleep();
        }
        self.dialog = None;
        self.cover = Some(Cover::Lock(Lock::default()));
        self.fingers = [None; FINGERS];
        self.home.release();
        self.redraw = true;
    }

    /// Ce qui remplace l'écran verrouillé : le code, s'il y en a un.
    fn under_lock(&self) -> Option<Cover> {
        self.locked
            .then(|| Cover::Code(Keypad::new("Ton code", "")))
    }

    /// Assombrit, puis éteint l'écran que personne ne touche.
    fn rest(&mut self) {
        let locked = matches!(self.cover, Some(Cover::Lock(_) | Cover::Code(_)));
        let held = self.fingers.iter().any(Option::is_some) || self.power.is_some();
        let busy = self.logo_until.is_some() || self.ringing.is_some();
        if self.phone.is_asleep() || busy || (held && !locked) {
            return;
        }
        let (limit, warning) = if locked {
            (LOCKED, LOCKED_WARNING)
        } else {
            let Some(limit) = self.phone.preferences().sleep.after() else {
                return;
            };
            let awake = self.cover.is_none() && self.dialog.is_none() && self.needs().awake;
            (if awake { AWAKE.max(limit) } else { limit }, WARNING)
        };
        let idle = self.used_at.elapsed();
        if idle >= limit {
            log("mise en veille");
            self.fall_asleep();
        } else if idle >= limit.saturating_sub(warning) {
            self.phone.dim();
        }
    }

    /// Ce que demande l'appli affichée.
    fn needs(&self) -> Needs {
        let app = self.current.and_then(|index| self.apps.get(index));
        app.map_or_else(Needs::default, |app| app.needs())
    }

    pub fn handle(&mut self, event: Event) {
        if self.stopping {
            return;
        }
        self.used_at = Instant::now();
        let dimmed = self.phone.stop_signal();
        match event {
            Event::Touch { finger, x, y } => {
                let height = self.canvas.height();
                let at = at(fraction(x) * WIDTH, fraction(y) * height);
                if dimmed {
                    // Ce toucher garde l'écran allumé, et rien d'autre.
                    let ignored = Finger {
                        target: Target::Nobody,
                        start: at,
                        last: at,
                    };
                    self.set_finger(finger, Some(ignored));
                }
                self.finger(finger, Some(at));
            }
            Event::Release { finger } => self.finger(finger, None),
            Event::Button {
                button: Button::Power,
                pressed: true,
            } => self.power = Some((Instant::now(), false)),
            Event::Button {
                button: Button::Power,
                pressed: false,
            } => {
                // Un appui long a déjà agi : le lever ne fait rien de plus.
                if let Some((_, false)) = self.power.take() {
                    if self.ringing.is_some() {
                        self.end_ringing(Some(ringing::Answer::Snooze));
                    } else {
                        self.toggle_screen();
                    }
                }
            }
            // N'importe quel bouton fait taire un réveil, pour dix minutes.
            Event::Button { pressed: true, .. } if self.ringing.is_some() => {
                self.end_ringing(Some(ringing::Answer::Snooze));
            }
            Event::Button {
                button,
                pressed: true,
            } => {
                self.phone.step_volume(button == Button::VolumeUp);
                if !self.phone.is_asleep() && self.logo_until.is_none() {
                    self.level_until = Some(Instant::now() + LEVEL);
                    self.top_changed = true;
                }
            }
            Event::Button { pressed: false, .. } => {}
        }
    }

    /// Suit un doigt, du moment où il se pose jusqu'au lever (`at` absent).
    fn finger(&mut self, finger: usize, at: Option<Point>) {
        if self.phone.is_asleep() || self.logo_until.is_some() {
            return;
        }
        let Some(slot) = self.fingers.get(finger).copied() else {
            return;
        };
        let (phase, state) = match (at, slot) {
            (Some(at), None) => {
                if self.lead.is_none() {
                    // Un nouveau doigt n'attend pas la fin d'un mouvement.
                    self.cut_motion();
                }
                let target = self.target(at);
                (
                    Phase::Down,
                    Finger {
                        target,
                        start: at,
                        last: at,
                    },
                )
            }
            (Some(at), Some(state)) => (Phase::Move, Finger { last: at, ..state }),
            (None, Some(state)) => (Phase::Up, state),
            (None, None) => return,
        };
        self.set_finger(finger, Some(state));
        let touch = Touch {
            finger,
            phase,
            at: state.last,
        };
        match state.target {
            Target::Bar if phase == Phase::Up => self.glide(Ending::OpenShade),
            Target::Bar => {
                if state.last.y - state.start.y >= gesture::BEGUN {
                    self.lead(finger, state, Ending::OpenShade);
                }
            }
            Target::Motion => self.follow(state.last, phase),
            Target::Cover if phase == Phase::Move && self.leaves_cover(state) => {
                let ending = match self.cover {
                    Some(Cover::Lock(_)) => Ending::Unlock,
                    Some(Cover::Switcher(_)) => Ending::Home,
                    _ => Ending::CloseShade,
                };
                self.lead(finger, state, ending);
            }
            Target::Edge(edge, _) => match (edge.judge(state.start, state.last), phase) {
                (Verdict::Gesture, _) => {
                    let ending = match edge {
                        Edge::Left => Ending::Back,
                        // Sur l'accueil, il n'y a plus qu'à choisir une appli.
                        Edge::Bottom if self.current.is_none() => Ending::Switch,
                        Edge::Bottom => Ending::Home,
                    };
                    self.lead(finger, state, ending);
                }
                (Verdict::Ordinary, _) => self.cede(finger),
                // Un simple appui, tout au bord.
                (Verdict::Unsure, Phase::Up) => {
                    self.cede(finger);
                    self.dispatch(Target::Screen(self.current), touch);
                }
                (Verdict::Unsure, _) => {}
            },
            Target::Screen(None) if phase == Phase::Move && self.lifts_home(state) => {
                self.home.release();
                self.lead(finger, state, Ending::Apps);
            }
            target => self.dispatch(target, touch),
        }
        if phase == Phase::Up {
            self.set_finger(finger, None);
        }
    }

    fn set_finger(&mut self, finger: usize, state: Option<Finger>) {
        if let Some(slot) = self.fingers.get_mut(finger) {
            *slot = state;
        }
    }

    /// À qui est un doigt qui se pose ici.
    fn target(&self, at: Point) -> Target {
        if self.lead.is_some() {
            return Target::Nobody;
        }
        if self.dialog.is_some() {
            return Target::Dialog;
        }
        if self.cover.is_some() {
            return Target::Cover;
        }
        let needs = self.needs();
        if at.y < BAR && !needs.alarm {
            return Target::Bar;
        }
        let listening = self.alerts.banner().is_none() || self.alerts.is_listening();
        if self.banner_shown && listening && self.banner.rect().contains(at) {
            return Target::Banner;
        }
        let edge = Edge::at(at, self.canvas.height());
        if self.current.is_none() {
            return match edge {
                Some(Edge::Bottom) => Target::Edge(Edge::Bottom, Instant::now()),
                _ => Target::Screen(None),
            };
        }
        match edge.filter(|_| !needs.whole_screen && !needs.alarm) {
            Some(edge) => Target::Edge(edge, Instant::now()),
            None if at.y < TOP => Target::Header,
            None => Target::Screen(self.current),
        }
    }

    /// Ce n'était pas un geste : l'appli reçoit le doigt depuis son début.
    fn cede(&mut self, finger: usize) {
        let target = Target::Screen(self.current);
        let Some(Some(state)) = self.fingers.get_mut(finger) else {
            return;
        };
        state.target = target;
        let Finger { start, last, .. } = *state;
        for (phase, at) in [(Phase::Down, start), (Phase::Move, last)] {
            self.dispatch(target, Touch { finger, phase, at });
        }
    }

    /// Vrai si ce doigt emporte ce qui couvre l'écran vers le haut.
    fn leaves_cover(&self, state: Finger) -> bool {
        let up = state.start.y - state.last.y;
        let straight = up >= gesture::BEGUN && up > (state.last.x - state.start.x).abs();
        straight
            && match &self.cover {
                Some(Cover::Lock(_)) => true,
                Some(Cover::Shade(shade)) => shade.follows(state.start.y),
                Some(Cover::Switcher(_)) => {
                    Edge::at(state.start, self.canvas.height()) == Some(Edge::Bottom)
                }
                Some(Cover::Welcome(_) | Cover::Arrival(_) | Cover::Code(_) | Cover::Alarm)
                | None => false,
            }
    }

    /// Vrai si ce doigt, posé sur l'accueil, monte vers toutes les applis.
    fn lifts_home(&self, state: Finger) -> bool {
        let up = state.start.y - state.last.y;
        self.current.is_none()
            && up >= gesture::BEGUN
            && up > (state.last.x - state.start.x).abs()
            && !self.home.scrolls(state.start)
            && self.launcher().is_some()
    }

    /// Un geste commence : l'écran suit ce doigt jusqu'à ce qu'il se lève.
    fn lead(&mut self, finger: usize, state: Finger, ending: Ending) {
        if let Some(Some(state)) = self.fingers.get_mut(finger) {
            state.target = Target::Motion;
        }
        let enough = if ending == Ending::Unlock {
            UNLOCK
        } else {
            ENOUGH
        };
        self.motion = Some(self.prepare(ending));
        self.lead = Some((Lead::new(state.start, enough), ending));
        self.follow(state.last, Phase::Move);
    }

    /// Le même mouvement, sans doigt : la flèche, ou un simple appui.
    fn glide(&mut self, ending: Ending) {
        let motion = self.prepare(ending);
        self.conclude(motion, ending, true);
    }

    fn follow(&mut self, at: Point, phase: Phase) {
        let (Some((lead, ending)), Some((motion, _))) = (&mut self.lead, &mut self.motion) else {
            return;
        };
        let now = Instant::now();
        let ending = *ending;
        if phase != Phase::Up {
            let (along, place) = match ending {
                Ending::Back => (at.x - lead.start.x, at.x - lead.start.x),
                // Le bas du volet est sous le doigt.
                Ending::OpenShade => (at.y - lead.start.y, BAR + motion.length() - at.y),
                _ => (lead.start.y - at.y, lead.start.y - at.y),
            };
            lead.moved(along, now);
            motion.follow(place);
            return;
        }
        let done = lead.is_enough(now);
        self.lead = None;
        if let Some(motion) = self.motion.take() {
            self.conclude(motion, ending, done);
        }
    }

    /// Fait tout de suite ce que le geste a décidé, et laisse l'image finir seule.
    fn conclude(&mut self, (mut motion, mut live): (Motion, Live), ending: Ending, done: bool) {
        if done {
            match ending {
                Ending::Back => {
                    self.close_tip();
                    self.back();
                }
                Ending::Home => self.show_screen(None),
                Ending::Apps => self.show_screen(self.launcher()),
                Ending::Switch => {
                    self.show_screen(None);
                    self.cover = Some(Cover::Switcher(Switcher::default()));
                }
                Ending::Unlock if self.locked => self.cover = self.under_lock(),
                Ending::Unlock | Ending::CloseShade => self.uncover(),
                Ending::OpenShade => {
                    self.cover = Some(Cover::Shade(Shade::default()));
                    if let Some(app) = self.shown_app() {
                        app.sleep();
                    }
                }
            }
        } else {
            live = Live::Nothing;
            if ending == Ending::CloseShade {
                self.cover = Some(Cover::Shade(Shade::default()));
            }
        }
        motion.settle(done != (ending == Ending::OpenShade));
        self.motion = Some((motion, live));
        self.redraw = true;
    }

    /// Dessine les deux écrans d'un mouvement, sans rien changer encore.
    fn prepare(&mut self, ending: Ending) -> (Motion, Live) {
        self.cut_motion();
        // Un bouton encore enfoncé resterait ainsi sur l'image gardée de l'appli.
        self.press = Press::default();
        self.top_changed = true;
        self.draw();
        if let Some(Cover::Lock(lock)) = &mut self.cover {
            lock.release();
        }
        let here = self.canvas.snapshot();
        let height = self.canvas.height();
        if self.cover.is_none()
            && let Some(app) = self.current.and_then(|index| self.apps.get(index))
        {
            self.recents.picture(app.name(), &self.canvas, &here);
        }
        let (current, cover) = (self.current, self.cover.take());
        let mut live = Live::Nothing;
        match ending {
            Ending::Back if self.shown_app().is_some_and(|app| app.header().back) => {
                // L'appli seule connaît l'écran d'avant : il sera dessiné dès qu'elle y est.
                live = Live::Beneath(false);
                let below = Rect::new(0.0, BAR, WIDTH, height - BAR);
                self.canvas.fill(below, theme::BACKGROUND);
            }
            Ending::Back | Ending::Home => {
                self.current = None;
                if self.phone.is_new() {
                    self.cover = Some(Cover::Welcome(Welcome::default()));
                }
                self.draw_all();
            }
            Ending::Switch => {
                self.current = None;
                self.refresh_pictures();
                self.cover = Some(Cover::Switcher(Switcher::default()));
                self.draw_all();
            }
            Ending::Apps => {
                self.current = self.launcher();
                if let Some(app) = self.shown_app() {
                    app.open();
                }
                self.draw_all();
            }
            Ending::Unlock | Ending::CloseShade => {
                if ending == Ending::Unlock {
                    self.cover = self.under_lock();
                }
                self.draw_all();
            }
            Ending::OpenShade => {
                self.alerts.read_all();
                self.cover = Some(Cover::Shade(Shade::default()));
                self.draw_all();
            }
        }
        let there = self.canvas.snapshot();
        let bottom = match [&cover, &self.cover] {
            [Some(Cover::Shade(shade)), _] | [_, Some(Cover::Shade(shade))] => shade.bottom(),
            _ => height,
        };
        self.current = current;
        self.cover = cover;
        let motion = match ending {
            Ending::OpenShade => Motion::new(here, there, Way::Up, bottom).hidden(),
            Ending::Back => Motion::new(there, here, Way::Right, height),
            _ => Motion::new(there, here, Way::Up, bottom),
        };
        (motion, live)
    }

    /// Refait les images des applis ouvertes qui datent d'un autre thème, ou d'une autre
    /// taille de texte. La toile sert de brouillon.
    fn refresh_pictures(&mut self) {
        let height = self.canvas.height();
        for name in self.recents.outdated(self.canvas.look()) {
            let Some(app) = self.apps.iter_mut().find(|app| app.name() == name) else {
                continue;
            };
            self.canvas.clear(theme::BACKGROUND);
            self.canvas
                .clipped(TOP, height, |canvas| app.draw(canvas, &self.phone, true));
            bars::header(&mut self.canvas, &app.header(), None, false);
            let screen = self.canvas.snapshot();
            self.recents.picture(&name, &self.canvas, &screen);
        }
    }

    /// Le doigt s'est arrêté en route vers l'accueil : les applis ouvertes prennent sa place
    /// sous l'écran qui monte.
    fn offer_switcher(&mut self) {
        let Some((mut motion, _)) = self.motion.take() else {
            return;
        };
        let current = self.current.take();
        self.cover = Some(Cover::Switcher(Switcher::default()));
        self.canvas.swap(&mut motion.beneath);
        self.refresh_pictures();
        self.draw_all();
        self.canvas.swap(&mut motion.beneath);
        (self.current, self.cover) = (current, None);
        self.motion = Some((motion, Live::Nothing));
        if let Some((_, ending)) = &mut self.lead {
            *ending = Ending::Switch;
        }
        self.phone.vibrate(DISCREET);
    }

    /// Ouvre une appli depuis sa tuile ou son image, qui grandit.
    fn open_from(&mut self, index: usize, tile: Option<Rect>) {
        if self.redraw {
            self.draw();
        }
        let here = self.canvas.snapshot();
        self.show_screen(Some(index));
        if let Some(tile) = tile {
            let height = self.canvas.height();
            let mut motion = Motion::new(here.clone(), here, Way::Grow(tile), height).hidden();
            motion.settle(false);
            self.motion = Some((motion, Live::Layer(false)));
        }
    }

    /// Passe tout de suite à la fin d'un mouvement. Un geste commencé est oublié.
    fn cut_motion(&mut self) {
        if self.motion.take().is_some() {
            self.redraw = true;
        }
        self.lead = None;
    }

    /// Dessine la suite du mouvement. Renvoie faux s'il n'y en a pas, ou plus.
    fn draw_motion(&mut self) -> bool {
        let Some((mut motion, mut live)) = self.motion.take() else {
            return false;
        };
        if motion.advance(Instant::now()) {
            self.redraw = true;
            return false;
        }
        if motion.is_settling() {
            // L'image est dessinée à sa place, une fois en entier, puis si l'appli la change.
            let image = match live {
                Live::Beneath(_) => Some(&mut motion.beneath),
                Live::Layer(_) => Some(&mut motion.layer),
                Live::Nothing => None,
            };
            if let (Some(image), Live::Beneath(ready) | Live::Layer(ready)) = (image, &mut live) {
                self.canvas.swap(image);
                if std::mem::replace(ready, true) {
                    self.draw_screen(false);
                    self.draw_top(false);
                } else {
                    self.draw_all();
                }
                self.canvas.swap(image);
            }
        }
        motion.draw(&mut self.canvas);
        self.motion = Some((motion, live));
        self.show();
        true
    }

    /// Dessine l'écran entier, sauf le bandeau et la question.
    fn draw_all(&mut self) {
        self.canvas.clear(theme::BACKGROUND);
        self.draw_screen(true);
        self.draw_top(true);
        self.draw_cover(true);
    }

    /// Retire ce qui couvre l'écran.
    fn uncover(&mut self) {
        self.cover = None;
        self.home.release();
        self.resume();
    }

    /// L'appli affichée reprend, si rien ne la couvre plus.
    fn resume(&mut self) {
        self.redraw = true;
        if self.cover.is_none()
            && self.dialog.is_none()
            && let Some(app) = self.shown_app()
        {
            app.wake();
        }
    }

    fn back(&mut self) {
        let inside = self.shown_app().is_some_and(|app| app.back());
        if !inside {
            self.show_screen(None);
        }
    }

    fn close_tip(&mut self) {
        let preferences = self.phone.preferences();
        if !preferences.tip_seen {
            self.phone.set_preferences(Preferences {
                tip_seen: true,
                ..preferences
            });
        }
    }

    /// Traite un toucher sur ce qui couvre l'écran.
    fn touch_cover(&mut self, touch: Touch) {
        match &mut self.cover {
            Some(Cover::Lock(lock)) => {
                let chosen = lock.touch(touch);
                if let Some(app) = chosen.and_then(|index| self.apps.get_mut(index)) {
                    let play = app.media() != Media::Playing;
                    app.set_playing(play);
                }
            }
            Some(Cover::Alarm) => {
                let answer = (self.ringing.as_mut())
                    .and_then(|(ringing, _)| ringing.touch(touch, Instant::now()));
                if answer.is_some() {
                    self.end_ringing(answer);
                }
            }
            Some(Cover::Code(keypad)) => {
                if let Some(digits) = keypad.touch(touch)
                    && self.phone.try_code(&digits)
                {
                    self.locked = false;
                    self.glide(Ending::Unlock);
                }
            }
            Some(Cover::Welcome(welcome)) => match welcome.touch(touch) {
                Some(welcome::Choice::Start) => {
                    self.phone.set_preferences(Preferences {
                        welcomed: true,
                        // Tout est nouveau : pas besoin de présenter la version.
                        version: self.phone.updates.running().unwrap_or_default(),
                        ..self.phone.preferences()
                    });
                    self.uncover();
                }
                Some(welcome::Choice::Open(place)) => self.open_settings(Some(place)),
                None => {}
            },
            Some(Cover::Arrival(arrival)) => {
                if arrival.touch(touch) {
                    self.phone.set_preferences(Preferences {
                        version: self.phone.updates.running().unwrap_or_default(),
                        ..self.phone.preferences()
                    });
                    self.uncover();
                }
            }
            Some(Cover::Switcher(switcher)) => match switcher.touch(touch) {
                Some(switcher::Wish::Open(index, place)) => self.open_from(index, Some(place)),
                Some(switcher::Wish::Close(index)) => self.ask_to_close(index),
                Some(switcher::Wish::Home) => self.show_screen(None),
                None => {}
            },
            Some(Cover::Shade(shade)) => {
                match shade.touch(touch, &mut self.phone, &mut self.alerts) {
                    Some(Wish::Close) => self.glide(Ending::CloseShade),
                    Some(Wish::Redraw) => self.redraw = true,
                    Some(Wish::Home) => self.show_screen(None),
                    Some(Wish::Apps) => self.glide(Ending::Switch),
                    Some(Wish::Settings) => self.open_settings(None),
                    None => {}
                }
            }
            None => {}
        }
    }

    fn open_settings(&mut self, place: Option<Place>) {
        let settings = self.apps.iter().position(|app| app.name() == "Réglages");
        if settings.is_none() {
            return;
        }
        self.show_screen(settings);
        if let (Some(place), Some(app)) = (place, self.shown_app()) {
            app.go_to(place);
        }
    }

    /// Traite un toucher sur le bandeau, ou sur le conseil.
    fn touch_banner(&mut self, touch: Touch) {
        let Some(reply) = self.banner.touch(touch) else {
            return;
        };
        let remedy = self.alerts.banner().map(|urgent| urgent.remedy);
        match remedy {
            Some(remedy) => {
                self.alerts.dismiss(reply == Reply::Act);
                self.top_changed = true;
                match remedy.filter(|_| reply == Reply::Act) {
                    Some(Remedy::Dim) => self.phone.set_brightness(THRIFTY),
                    Some(Remedy::See) => self.open_settings(Some(Place::Version)),
                    Some(Remedy::Code) => self.open_settings(Some(Place::Sim)),
                    Some(Remedy::Read) => {
                        if let Some(index) = self.place_of(MESSAGES) {
                            self.show_screen(Some(index));
                        }
                    }
                    None => {}
                }
            }
            None => self.close_tip(),
        }
    }

    /// L'utilisateur a répondu à une question.
    fn carry_out_deed(&mut self, deed: Deed) {
        if let Deed::Stop(stop) = deed {
            self.stop(stop);
            return;
        }
        self.dialog = None;
        match deed {
            Deed::Reopen(index) => self.show_screen(Some(index)),
            Deed::Close(index) => {
                self.close_for_good(index);
                self.redraw = true;
            }
            Deed::Access(index, right, allowed) => {
                self.grant_access(index, right, allowed);
                self.resume();
            }
            Deed::Store(answer) => {
                self.resume();
                let mut plans = std::mem::take(&mut self.plans).into_iter();
                self.carry_out(plans.nth(answer).unwrap_or(Plan::Nothing));
            }
            Deed::GoBack => {
                if self.phone.updates.go_back() {
                    self.stop(Stop::Reboot);
                } else {
                    self.resume();
                }
            }
            Deed::Journal => self.show_screen(self.built_in("Journal")),
            Deed::AskToClose(index) => {
                self.resume();
                self.ask_to_close(index);
            }
            Deed::Arrange => {
                self.show_screen(self.launcher());
                if let Some(app) = self.shown_app() {
                    app.go_to(Place::Arrange);
                }
            }
            Deed::Place(index, placed) => {
                let desk = &mut self.phone.desk;
                if let Some(key) = desk.of(index).map(|entry| entry.key.clone()) {
                    if placed {
                        desk.pin(&key);
                    } else {
                        desk.unpin(&key);
                    }
                }
                self.resume();
            }
            Deed::Nothing | Deed::Stop(_) => self.resume(),
        }
    }

    /// Un doigt posé sur un écran qui n'est plus affiché est ignoré.
    fn dispatch(&mut self, target: Target, touch: Touch) {
        match target {
            Target::Nobody | Target::Bar | Target::Motion | Target::Edge(..) => {}
            Target::Dialog => {
                let deed = self.dialog.as_mut().and_then(|(dialog, deeds)| {
                    let chosen = dialog.touch(touch)?;
                    Some(deeds.get(chosen).copied().unwrap_or(Deed::Nothing))
                });
                if let Some(deed) = deed {
                    self.carry_out_deed(deed);
                }
            }
            _ if self.dialog.is_some() => {}
            Target::Cover => self.touch_cover(touch),
            _ if self.cover.is_some() => {}
            Target::Banner => self.touch_banner(touch),
            Target::Header => {
                let pressed = self.press.current();
                let back = if self.needs().alarm {
                    Rect::default()
                } else {
                    bars::BACK
                };
                let chosen = self.press.handle(touch, &[back, self.action]);
                self.top_changed |= pressed != self.press.current();
                match chosen {
                    Some(0) => self.glide(Ending::Back),
                    Some(_) => {
                        if let Some(app) = self.shown_app() {
                            app.action();
                        }
                    }
                    None => {}
                }
            }
            Target::Screen(screen) if screen == self.current => match screen {
                None => match self.home.touch(touch) {
                    Some(Choice::Open(app, icon)) => self.open_from(app, Some(icon)),
                    Some(Choice::All(bar)) => {
                        if let Some(launcher) = self.launcher() {
                            self.open_from(launcher, Some(bar));
                        }
                    }
                    Some(Choice::Sheet(_)) | None => {}
                },
                Some(index) => {
                    if let Some(app) = self.apps.get_mut(index) {
                        app.touch(touch, &mut self.phone);
                    }
                    match self.phone.errand.take() {
                        Some(Errand::Stop(stop)) => self.ask(stop),
                        Some(Errand::GoBack(number)) => self.ask_to_go_back(number),
                        Some(Errand::Install) => self.install_version(),
                        Some(Errand::Open(app, icon)) => self.open_from(app, icon),
                        Some(Errand::Settings(place)) => self.open_settings(Some(place)),
                        Some(Errand::Journal) => self.show_screen(self.built_in("Journal")),
                        None => {}
                    }
                }
            },
            Target::Screen(_) => {}
        }
    }

    /// L'appli affichée.
    fn shown_app(&mut self) -> Option<&mut Box<dyn App>> {
        self.apps.get_mut(self.current?)
    }

    fn show_screen(&mut self, screen: Option<usize>) {
        if let Some(app) = self.current.and_then(|index| self.apps.get_mut(index)) {
            app.close();
        }
        self.cut_motion();
        self.current = screen;
        self.cover = None;
        self.home.release();
        self.press = Press::default();
        if let Some(app) = screen.and_then(|index| self.apps.get_mut(index)) {
            app.open();
            if app.name() != launcher::NAME {
                self.recents.visit(app.name());
            }
            log(&format!("ouvre {}", app.name()));
        } else {
            log("accueil");
        }
        self.redraw = true;
    }

    /// Demande confirmation avant un arrêt choisi dans une appli.
    fn ask(&mut self, stop: Stop) {
        let loss = self.stop_loss();
        let (question, detail, verb) = match stop {
            Stop::PowerOff => ("Éteindre le téléphone ?", loss.as_str(), TURN_OFF),
            Stop::Reboot => ("Redémarrer le téléphone ?", CLOSING, RESTART),
            Stop::Fastboot => (
                "Installer une version ?",
                "Le téléphone redémarre et attend l'ordinateur, branché en USB.",
                RESTART,
            ),
        };
        let answers = [CANCEL, verb].map(Answer::new);
        self.pose(
            Dialog::new(question, detail, answers),
            vec![Deed::Nothing, Deed::Stop(stop)],
        );
    }

    fn ask_to_go_back(&mut self, number: u32) {
        let question = format!("Revenir à Rustine {number} ?");
        let current = self.phone.updates.running().unwrap_or_default();
        let detail =
            format!("Le téléphone redémarre. Tu pourras réinstaller la {current} plus tard.");
        let answers = [CANCEL, "Revenir"].map(Answer::new);
        let deeds = vec![Deed::Nothing, Deed::GoBack];
        self.pose(Dialog::new(&question, &detail, answers), deeds);
    }

    /// L'utilisateur a choisi « Installer », sur un écran qui annonce le redémarrage.
    fn install_version(&mut self) {
        if let Some(app) = self.shown_app() {
            app.sleep();
        }
        if self.phone.updates.install() {
            self.stop(Stop::Reboot);
        } else {
            self.redraw = true;
        }
    }

    /// Une nouvelle version se dit une seule fois, sans bruit : elle n'a rien d'urgent.
    fn announce_version(&mut self) {
        const KEY: &str = "rustine";
        if let Some((number, size)) = self.phone.updates.take_announcement() {
            let title = format!("Rustine {number} est disponible");
            let alert = alert(&self.phone, KEY, icons::RUSTINE, &title, String::new());
            let advice = format!("{}, à installer quand tu veux", units::size(size));
            self.alerts.announce(alert, &advice, Some(Remedy::See));
        }
        // Une version qui n'a pas démarré se dit sur l'accueil, quand plus rien ne le couvre.
        let free = self.current.is_none() && self.cover.is_none() && self.dialog.is_none();
        if !free || self.logo_until.is_some() || self.phone.is_asleep() {
            return;
        }
        if let Some((failed, running)) = self.phone.updates.take_failure() {
            let question = format!("Rustine est revenue à la version {running}");
            let detail = format!(
                "La {failed} n'a pas bien démarré. Tes notes et tes réglages n'ont pas bougé."
            );
            let answers = ["Journal", "Fermer"].map(Answer::new);
            let deeds = vec![Deed::Journal, Deed::Nothing];
            self.pose(Dialog::new(&question, &detail, answers), deeds);
        }
    }

    /// Cette version a fait ses preuves, si elle a un écran.
    pub fn confirm_version(&mut self) {
        if self.display.is_some() {
            self.phone.updates.confirm();
        }
    }

    /// Après un appui long sur Power. Annuler est en bas, le plus près du pouce.
    fn ask_how_to_stop(&mut self) {
        let answers = [
            Answer::new(RESTART).icon(icons::REBOOT),
            Answer::new(TURN_OFF).icon(icons::POWER_OFF),
            Answer::new(CANCEL),
        ];
        let dialog = Dialog::new("Arrêter le téléphone ?", &self.stop_loss(), answers);
        self.pose(
            dialog,
            vec![
                Deed::Stop(Stop::Reboot),
                Deed::Stop(Stop::PowerOff),
                Deed::Nothing,
            ],
        );
    }

    fn pose(&mut self, dialog: Dialog, deeds: Vec<Deed>) {
        self.cut_motion();
        if matches!(self.cover, Some(Cover::Shade(_))) {
            self.cover = None;
        }
        self.dialog = Some((dialog, deeds));
        self.redraw = true;
        // L'appli enregistre son travail avant un arrêt possible.
        if let Some(app) = self.shown_app() {
            app.sleep();
        }
    }

    fn stop(&mut self, stop: Stop) {
        self.stopping = true;
        self.logo();
        self.show();
        phone::stop(stop);
    }

    fn toggle_screen(&mut self) {
        if self.phone.is_asleep() {
            self.resume();
            self.draw();
            self.phone.wake();
        } else {
            self.fall_asleep();
        }
    }

    /// Éteint l'écran. Il se rallumera verrouillé, et une question restée sans réponse est
    /// oubliée.
    fn fall_asleep(&mut self) {
        self.cut_motion();
        self.phone.sleep();
        if let Some(app) = self.shown_app() {
            app.sleep();
        }
        self.dialog = None;
        if !matches!(self.cover, Some(Cover::Welcome(_))) {
            self.cover = Some(Cover::Lock(Lock::default()));
        }
        self.locked |= self.phone.code().is_some();
        self.fingers = [None; FINGERS];
        self.home.release();
    }

    /// Applique les couleurs et la taille du texte, si elles ont changé.
    fn follow_look(&mut self) {
        let look = self.phone.look();
        if look == self.canvas.look() {
            return;
        }
        self.canvas.set_look(look);
        let height = self.canvas.height();
        for app in &mut self.apps {
            app.set_look(look, height);
        }
        self.redraw = true;
    }

    /// Dessine ce qui a changé et l'envoie à l'écran.
    pub fn draw(&mut self) {
        self.open_display();
        self.follow_look();
        // Écran éteint : seul un dessin complet, juste avant le réveil, est utile.
        let hidden = self.phone.is_asleep() && !self.redraw;
        if self.stopping || self.logo_until.is_some() || hidden {
            return;
        }
        if self.draw_motion() {
            return;
        }
        if self.cover.is_none() && self.current.is_none() && self.phone.is_new() {
            self.cover = Some(Cover::Welcome(Welcome::default()));
            self.redraw = true;
        }
        if self.cover.is_none()
            && self.current.is_none()
            && self.dialog.is_none()
            && let Some(number) = self.phone.new_version()
        {
            let arrival = Arrival::new(number, self.phone.updates.news());
            self.cover = Some(Cover::Arrival(arrival));
            self.redraw = true;
        }
        let note = self.note();
        // Ce qui était sous un bandeau fermé est à refaire.
        self.redraw |= self.banner_shown && note.is_none();
        let full = std::mem::take(&mut self.redraw);
        if full {
            self.canvas.clear(theme::BACKGROUND);
        }
        self.draw_screen(full);
        self.draw_top(full);
        self.draw_cover(full);
        if let Some((content, anchor)) = &note {
            // L'appli a pu dessiner par-dessus.
            let full = full || !self.banner_shown || self.canvas.has_changes();
            self.banner.draw(&mut self.canvas, content, *anchor, full);
            self.alerts.mark_shown();
        } else {
            self.banner = Banner::default();
        }
        self.banner_shown = note.is_some();
        if let Some((dialog, _)) = &mut self.dialog {
            dialog.draw(&mut self.canvas, full);
        }
        self.show();
    }

    /// Le bandeau à montrer : une alerte, sinon le conseil du début.
    fn note(&self) -> Option<(Content, Anchor)> {
        let needs = self.needs();
        let covered = self.cover.is_some() || self.dialog.is_some();
        if covered || needs.whole_screen || needs.alarm {
            return None;
        }
        if let Some(urgent) = self.alerts.banner() {
            let top = if self.current.is_some() { TOP } else { BAR };
            let content = Content {
                picture: Picture::Alert(urgent.alert.icon.clone()),
                title: if urgent.alert.detail.is_empty() {
                    urgent.alert.title.clone()
                } else {
                    format!("{}, {}", urgent.alert.title, urgent.alert.detail)
                },
                detail: urgent.advice.clone(),
                button: urgent.remedy.map(|remedy| match remedy {
                    Remedy::Dim => "Baisser la luminosité",
                    Remedy::See => "Voir",
                    Remedy::Read => "Lire",
                    Remedy::Code => "Taper le code",
                }),
            };
            return Some((content, Anchor::Top(top + 4.0)));
        }
        let unseen = !self.phone.preferences().tip_seen;
        let in_app = self.current.is_some() && self.current != self.launcher();
        (unseen && in_app && !needs.keyboard).then(|| {
            let content = Content {
                picture: Picture::Slide,
                title: "Essaie".to_owned(),
                detail: "Pars du bord gauche et glisse pour revenir.".to_owned(),
                button: None,
            };
            (content, Anchor::Bottom(self.canvas.height() - TIP_BOTTOM))
        })
    }

    /// L'accueil ou l'appli.
    fn draw_screen(&mut self, full: bool) {
        let visible = match &self.cover {
            Some(Cover::Shade(_)) => full,
            Some(_) => false,
            None => full || self.dialog.is_none(),
        };
        if !visible {
            return;
        }
        let app = self.current.and_then(|index| self.apps.get_mut(index));
        if let Some(app) = app {
            let height = self.canvas.height();
            self.canvas
                .clipped(TOP, height, |canvas| app.draw(canvas, &self.phone, full));
        } else {
            self.home.draw(&mut self.canvas, &self.phone, full);
        }
    }

    /// La barre d'état, et l'en-tête ou le volume.
    fn draw_top(&mut self, full: bool) {
        let header = self.shown_app().map(|app| app.header());
        if header.as_ref().is_some_and(|header| *header != self.header) {
            self.header = header.unwrap_or_default();
            self.top_changed = true;
        }
        let in_app = self.current.is_some() && self.cover.is_none();
        let alarm = in_app && self.needs().alarm;
        self.top_changed |= alarm != self.alarm_shown;
        if !full && !self.top_changed {
            return;
        }
        self.top_changed = false;
        self.alarm_shown = alarm;
        let canvas = &mut self.canvas;
        if in_app {
            let pressed = self.press.current();
            self.action = bars::header(canvas, &self.header, pressed, alarm);
        }
        // L'heure est déjà en grand sur l'accueil et sur l'écran verrouillé.
        let small = in_app
            || matches!(
                self.cover,
                Some(
                    Cover::Shade(_)
                        | Cover::Switcher(_)
                        | Cover::Code(_)
                        | Cover::Arrival(_)
                        | Cover::Alarm
                )
            );
        let name = (!small).then_some("Rustine");
        let unread = self.alerts.unread() > 0;
        let paper = match &self.cover {
            Some(Cover::Arrival(arrival)) => Some(arrival.colors()),
            Some(Cover::Alarm) => Some(Ringing::colors()),
            _ => alarm.then(|| bars::colors(true)),
        };
        bars::status(canvas, &self.phone.status, name, unread, paper);
    }

    /// Ce qui couvre l'écran, puis le volume.
    fn draw_cover(&mut self, full: bool) {
        let alarm = self.coming_alarm().map(|ring| {
            let hour = Clock::at(ring.at).time();
            let activity = Activity {
                name: "Réveil".to_owned(),
                detail: if ring.is_snoozed() {
                    format!("Repoussé à {hour}")
                } else {
                    format!("À {hour}")
                },
                loss: String::new(),
            };
            (self.alarm_icon(), activity)
        });
        let (canvas, phone) = (&mut self.canvas, &self.phone);
        match &mut self.cover {
            Some(Cover::Alarm) => {
                if let Some((ringing, _)) = &mut self.ringing {
                    ringing.draw(canvas, phone.status.clock, full);
                }
            }
            Some(Cover::Shade(shade)) => {
                shade.draw(canvas, phone, (&self.alerts, self.recents.count()), full);
            }
            Some(Cover::Switcher(switcher)) => {
                switcher.draw(canvas, &self.recents, &self.apps, full);
            }
            Some(Cover::Welcome(welcome)) => welcome.draw(canvas, full),
            Some(Cover::Arrival(arrival)) => arrival.draw(canvas, full),
            Some(Cover::Code(keypad)) => {
                let (tries, now) = (phone.tries(), Instant::now());
                keypad.explain(tries.words(now), tries.wait(now).is_some());
                keypad.draw(canvas, BAR, full);
            }
            Some(Cover::Lock(lock)) => {
                let quiet = self.apps.iter().filter(|app| app.media() == Media::Off);
                let activities = quiet.filter_map(|app| {
                    // Une appli qui écoute est toujours nommée, même si elle n'en dit rien.
                    let listening = app.listens().then(|| Activity {
                        name: app.name().to_owned(),
                        detail: "Écoute le micro".to_owned(),
                        loss: String::new(),
                    });
                    Some((app.icon(), app.activity().or(listening)?))
                });
                let media = self.apps.iter().enumerate().filter_map(|(index, app)| {
                    let playing = app.media() == Media::Playing;
                    let activity = app.activity().filter(|_| app.media() != Media::Off)?;
                    Some((app.icon(), activity, index, playing))
                });
                let content = lock::Content {
                    clock: phone.status.clock,
                    activities: activities.chain(alarm).collect(),
                    media: media.collect(),
                    unread: self.alerts.unread(),
                };
                lock.draw(canvas, content, full);
            }
            None => {}
        }
        // Le volet a déjà son curseur, et la question occupe l'attention.
        let free = !matches!(self.cover, Some(Cover::Shade(_)));
        if self.level_until.is_some() && free {
            let in_app = self.current.is_some() && self.cover.is_none();
            let height = if in_app { TOP - BAR } else { bars::LEVEL };
            let percent = volume_percent(&self.phone);
            bars::level(&mut self.canvas, percent, height);
        }
    }

    /// Le symbole seul : le premier écran, et le dernier.
    fn logo(&mut self) {
        let side = 192.0;
        let corner = at((WIDTH - side) / 2.0, (self.canvas.height() - side) / 2.0);
        self.canvas.clear(theme::BACKGROUND);
        welcome::symbol(&mut self.canvas, corner, side);
    }

    /// Ouvre l'écran s'il manque. Son pilote peut démarrer après l'interface.
    fn open_display(&mut self) {
        if self.display.is_some() {
            return;
        }
        let opened = Display::open(Path::new("/dev/fb0")).and_then(|display| {
            let (width, height) = display.size();
            let canvas = Canvas::new(width, height).map_err(std::io::Error::other)?;
            Ok((display, canvas))
        });
        match opened {
            Ok((display, canvas)) => {
                self.display = Some(display);
                let look = self.canvas.look();
                self.canvas = canvas;
                self.canvas.set_look(look);
                self.redraw = true;
            }
            Err(e) => self.report(&e),
        }
    }

    /// Envoie les changements à l'écran. Il sera rouvert plus tard s'il refuse.
    fn show(&mut self) {
        if let Some(display) = &mut self.display
            && let Err(e) = display.show(&mut self.canvas)
        {
            self.display = None;
            self.report(&e);
        }
    }

    fn report(&mut self, error: &std::io::Error) {
        let error = error.to_string();
        if error != self.display_error {
            log(&format!("ecran : {error}"));
            self.display_error = error;
        }
    }
}

/// Position en 65536es, comme fraction de 1. Exacte : un `f32` garde 24 bits.
#[allow(clippy::cast_precision_loss)]
fn fraction(part: u32) -> f32 {
    part as f32 / 65_536.0
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, env, path::PathBuf, rc::Rc};

    use commun::Reading;

    use super::*;
    use crate::{
        access::{Right, Rights},
        drawing::Drawing,
        preferences::{Colors, Preferences},
        settings::Settings,
        terminal::Terminal,
        updates::Updates,
    };
    use appli::{icons, protocol::Activity, text, theme::Rgb};

    fn ui() -> Result<Ui, &'static str> {
        let mut phone = Phone::default();
        // Sinon, les couleurs dépendraient de l'heure de l'essai.
        phone.set_preferences(Preferences {
            colors: Colors::Night,
            tip_seen: true,
            welcomed: true,
            ..phone.preferences()
        });
        phone.status.usb = true;
        phone.status.wifi = true;
        phone.status.battery = Some(Reading {
            percent: 100,
            estimated: true,
            charging: true,
            microvolts: None,
        });
        phone.status.clock = appli::clock::Clock::at(1_798_816_200);
        let mut terminal = Terminal::shell();
        terminal.feed("/ # uname -m\r\narmv7l\r\n/ # ls\r\n\x1b[1;34mbin\x1b[m  init  \x1b[1;34mdata\x1b[m  \x1b[1;32mhello\x1b[m\r\n/ # echo \"d\u{e9}j\u{e0} 100 % {ok} ~ 0Oo1lI\"\r\n\x1b[7m inverse \x1b[m\r\n/ # ");
        let apps: Vec<Box<dyn App>> = vec![
            Box::new(Drawing::default()),
            Box::new(terminal),
            Box::new(Terminal::journal()),
            Box::new(Settings::with_storage()),
        ];
        let mut ui = Ui::new(apps, phone)?;
        list(&mut ui);
        Ok(ui)
    }

    /// Les applis ont changé : l'accueil le sait, comme après `tick`.
    fn list(ui: &mut Ui) {
        ui.listed_open = Some(false);
        ui.follow_desk();
    }

    /// Un téléphone garni, avec la liste des applis. Renvoie aussi le numéro de celle-ci.
    fn full() -> Result<(Ui, usize), &'static str> {
        let mut ui = ui()?;
        for id in [
            "bloc-notes",
            "calculatrice",
            "demineur",
            "depot",
            "dictaphone",
            "horloge",
            "lecture",
            "listes",
            "magasin",
            "meteo",
            "musique",
            "radio",
            "rapiece",
            "reveil",
            "rythme",
            "snake",
        ] {
            let package = Package::from_sources(id).ok_or("appli illisible")?;
            ui.apps.push(Box::new(Busy {
                running: ["musique", "reveil"].contains(&&*package.id),
                package: Some(package),
                ..Busy::default()
            }));
        }
        ui.apps.push(Box::new(launcher::Launcher::default()));
        ui.phone.desk = desk::Desk::default();
        list(&mut ui);
        let launcher = ui.launcher().ok_or("pas de liste")?;
        Ok((ui, launcher))
    }

    fn placed(ui: &Ui) -> Vec<&str> {
        let places = ui.phone.desk.places();
        places.map(|e| e.map_or("-", |e| e.name.as_str())).collect()
    }

    /// Garde le doigt ici.
    fn hold(ui: &mut Ui, x: f32, y: f32) {
        ui.draw();
        ui.finger(0, Some(at(x, y)));
        std::thread::sleep(Duration::from_millis(510));
        ui.follow_held_fingers();
        for app in &mut ui.apps {
            app.tick();
        }
        ui.serve_requests();
        ui.draw();
        ui.finger(0, None);
    }

    /// Pose puis lève un doigt, avec un dessin entre les deux.
    fn tap(ui: &mut Ui, x: f32, y: f32) {
        ui.follow_desk();
        ui.draw();
        ui.finger(0, Some(at(x, y)));
        ui.draw();
        ui.finger(0, None);
        settle(ui);
    }

    /// Passe à la fin du mouvement.
    fn settle(ui: &mut Ui) {
        ui.cut_motion();
        ui.draw();
    }

    /// Avec `RUSTINE_CAPTURES=dossier`, garde l'image pour la regarder.
    fn capture(ui: &mut Ui, name: &str) {
        ui.draw();
        if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
            let path = PathBuf::from(folder).join(format!("{name}.ppm"));
            assert!(ui.canvas.save(&path).is_ok());
        }
    }

    fn pixel(ui: &Ui, x: f32, y: f32) -> Option<Rgb> {
        ui.canvas.pixel(x, y)
    }

    #[test]
    fn navigates_between_home_and_apps() -> Result<(), &'static str> {
        let mut ui = ui()?;
        capture(&mut ui, "accueil");
        // Rien sous l'encoche, même dans le cas le plus large.
        let half = crate::app::NOTCH_WIDTH / 2.0;
        let mut hidden = (0..=u8::MAX)
            .map(f32::from)
            .filter(|x| (x - 180.0).abs() < half);
        assert!(hidden.all(|x| pixel(&ui, x, 16.0) == Some(theme::BACKGROUND.rgb(false))));
        // Réglages, puis Dessin.
        ui.phone.desk.pin(".Dessin");
        tap(&mut ui, 180.0, 624.0);
        assert_eq!(ui.current, Some(0));
        capture(&mut ui, "dessin-vide");
        ui.finger(0, Some(at(60.0, 200.0)));
        ui.finger(0, Some(at(300.0, 200.0)));
        ui.finger(0, None);
        tap(&mut ui, 118.0, 680.0);
        ui.finger(0, Some(at(60.0, 300.0)));
        ui.finger(1, Some(at(60.0, 400.0)));
        ui.finger(0, Some(at(300.0, 300.0)));
        ui.finger(1, Some(at(300.0, 760.0)));
        ui.finger(0, None);
        ui.finger(1, None);
        capture(&mut ui, "dessin");
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::PATCH.rgb(false)));
        assert_eq!(pixel(&ui, 180.0, 580.0), Some(theme::VALVE.rgb(false)));
        // Le dessin revient après l'accueil, mais pas après « Effacer ».
        tap(&mut ui, 24.0, 60.0);
        assert_eq!(ui.current, None);
        tap(&mut ui, 180.0, 624.0);
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::PATCH.rgb(false)));
        tap(&mut ui, 270.0, 740.0);
        capture(&mut ui, "dessin-efface");
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::BACKGROUND.rgb(false)));
        Ok(())
    }

    #[test]
    fn settings_change_the_whole_phone() -> Result<(), &'static str> {
        let mut ui = ui()?;
        tap(&mut ui, 66.0, 624.0);
        assert_eq!(ui.current, Some(3));
        capture(&mut ui, "reglages");
        tap(&mut ui, 265.0, 364.0);
        capture(&mut ui, "son");
        assert_eq!(ui.header.title, "Son et vibration");
        // Le curseur, tout à gauche, puis la vibration.
        tap(&mut ui, 60.0, 152.0);
        assert_eq!(ui.phone.preferences().volume, 0);
        tap(&mut ui, 180.0, 335.0);
        assert!(!ui.phone.preferences().vibration);
        capture(&mut ui, "son-muet");
        tap(&mut ui, 24.0, 60.0);
        tap(&mut ui, 90.0, 364.0);
        sizes(&mut ui, "ecran");
        assert_eq!(ui.header.title, "Écran");
        tap(&mut ui, 180.0, 580.0);
        capture(&mut ui, "mise-en-veille");
        assert_eq!(ui.header.title, "Mise en veille");
        // « 5 minutes ».
        tap(&mut ui, 180.0, 240.0);
        let sleep = ui.phone.preferences().sleep;
        assert_eq!(sleep, crate::preferences::Sleep::FiveMinutes);
        // La veille se règle depuis « Écran » : la flèche y ramène.
        tap(&mut ui, 24.0, 60.0);
        assert_eq!(ui.header.title, "Écran");
        // « Jour », puis « Très grand ».
        tap(&mut ui, 293.0, 258.0);
        assert_eq!(pixel(&ui, 4.0, 4.0), Some(theme::BACKGROUND.rgb(true)));
        capture(&mut ui, "affichage-jour");
        tap(&mut ui, 293.0, 426.0);
        assert!((ui.canvas.line(text::LABEL) - 36.0).abs() < 0.01);
        capture(&mut ui, "affichage-grand");
        tap(&mut ui, 24.0, 60.0);
        capture(&mut ui, "reglages-grand");
        ui.ask(Stop::Fastboot);
        capture(&mut ui, "installer-grand");
        tap(&mut ui, 90.0, 740.0);
        tap(&mut ui, 24.0, 60.0);
        capture(&mut ui, "accueil-grand");
        ui.show_screen(Some(0));
        capture(&mut ui, "dessin-grand");
        ui.current = Some(1);
        ui.redraw = true;
        capture(&mut ui, "terminal-grand");
        Ok(())
    }

    #[test]
    fn a_finger_kept_on_a_closed_screen_does_nothing() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.draw();
        ui.finger(1, Some(at(270.0, 740.0)));
        ui.ask_how_to_stop();
        ui.draw();
        ui.finger(1, None);
        assert!(ui.dialog.is_some() && !ui.stopping);
        capture(&mut ui, "eteindre");
        // « Annuler ».
        tap(&mut ui, 180.0, 740.0);
        assert!(ui.dialog.is_none() && !ui.stopping);
        Ok(())
    }

    #[test]
    fn terminal_shows_text_and_keyboard() -> Result<(), &'static str> {
        let mut ui = ui()?;
        // Affiché sans lancer de shell.
        ui.current = Some(1);
        capture(&mut ui, "terminal");
        // Touche « 123 », puis retour et flèche tenue.
        tap(&mut ui, 30.0, 740.0);
        capture(&mut ui, "clavier-123");
        tap(&mut ui, 30.0, 690.0);
        ui.finger(0, Some(at(20.0, 60.0)));
        capture(&mut ui, "clavier-accents");
        ui.finger(0, None);
        // Remonter fait apparaître le chemin du retour.
        ui.press = Press::default();
        let mut terminal = Terminal::shell();
        for line in 0..60 {
            terminal.feed(&format!("ligne {line}\r\n"));
        }
        ui.apps = vec![Box::new(terminal)];
        ui.current = Some(0);
        ui.redraw = true;
        slide(&mut ui, at(180.0, 150.0), at(180.0, 300.0));
        sizes(&mut ui, "terminal-remonte");
        let bottom = ui.canvas.height() - appli::keyboard::HEIGHT;
        let button = bottom - 20.0;
        assert_eq!(pixel(&ui, 60.0, button), Some(theme::BACKGROUND.rgb(false)));
        tap(&mut ui, 180.0, bottom - 40.0);
        capture(&mut ui, "terminal-fin");
        Ok(())
    }

    /// Réglages d'un téléphone qui connaît ces mises à jour, ouverts sur la version.
    fn version(updates: Updates) -> Result<Ui, &'static str> {
        let mut ui = ui()?;
        ui.phone.updates = updates;
        ui.show_screen(Some(3));
        if let Some(app) = ui.shown_app() {
            app.go_to(Place::Version);
        }
        Ok(ui)
    }

    #[test]
    fn version_screens_fit() -> Result<(), &'static str> {
        use crate::updates::{
            Problem,
            tests::{downloading, release, sample},
        };
        let known = || Some(release(22));
        let mut ui = version(sample(false, known(), None))?;
        tap(&mut ui, 24.0, 60.0);
        ui.show_screen(Some(3));
        sizes(&mut ui, "version-reglages");
        assert_eq!(pixel(&ui, 156.0, 650.0), Some(theme::PATCH.rgb(false)));
        // Sa tuile ouvre l'écran de la version.
        tap(&mut ui, 95.0, 688.0);
        assert_eq!(ui.header.title, "Rustine");
        sizes(&mut ui, "version-disponible");
        for (name, ready, wanted, problem) in [
            ("a-jour", false, None, None),
            ("pas-cherche", false, None, Some(Problem::Search)),
            ("coupee", false, known(), Some(Problem::Cut)),
            ("abimee", false, known(), Some(Problem::Damaged)),
            ("partie", false, known(), Some(Problem::Gone)),
            ("prete", true, known(), None),
        ] {
            sizes(
                &mut version(sample(ready, wanted, problem))?,
                &format!("version-{name}"),
            );
        }

        let mut ui = version(sample(false, known(), None))?;
        ui.phone.status.wifi = false;
        capture(&mut ui, "version-sans-wifi");
        // « Réglages Wi-Fi », puis la flèche ramène ici.
        tap(&mut ui, 180.0, 740.0);
        assert_eq!(ui.header.title, "Wi-Fi");
        tap(&mut ui, 24.0, 60.0);
        assert_eq!((ui.current, ui.header.title.as_str()), (Some(3), "Rustine"));

        let updates = downloading(sample(false, known(), None), 3_000_000);
        let mut ui = version(updates.map_err(|_| "sleep")?)?;
        sizes(&mut ui, "version-telechargement");
        assert_eq!(ui.header.title, "Rustine 22");
        // « Annuler ».
        tap(&mut ui, 180.0, 740.0);
        assert_eq!(ui.header.title, "Rustine");

        let mut ui = version(sample(true, known(), None))?;
        ui.phone.status.battery = Some(Reading {
            percent: 14,
            estimated: false,
            charging: false,
            microvolts: None,
        });
        capture(&mut ui, "version-batterie");
        // « Installer » ne répond pas.
        tap(&mut ui, 270.0, 740.0);
        assert!(!ui.stopping && ui.phone.updates.problem().is_none());
        // « Plus tard ».
        tap(&mut ui, 90.0, 740.0);
        assert_eq!(ui.header.title, "Réglages");
        Ok(())
    }

    #[test]
    fn versions_are_announced_and_changed_on_request() -> Result<(), &'static str> {
        use crate::updates::tests::{release, sample};
        let mut ui = version(sample(false, None, None))?;
        ui.draw();
        // « Revenir à Rustine 20 », puis « Annuler ».
        tap(&mut ui, 180.0, 410.0);
        assert!(ui.dialog.is_some());
        capture(&mut ui, "version-revenir");
        tap(&mut ui, 90.0, 740.0);
        assert!(ui.dialog.is_none() && !ui.stopping);
        // « Installer par câble ».
        tap(&mut ui, 180.0, 474.0);
        capture(&mut ui, "installer");
        assert!(ui.dialog.is_some());
        tap(&mut ui, 90.0, 740.0);

        // Une alerte, dont le bouton ouvre l'écran de la version.
        ui.show_screen(Some(2));
        ui.phone.updates = sample(false, Some(release(22)), None);
        ui.announce_version();
        ui.draw();
        ui.alerts.settle();
        sizes(&mut ui, "version-alerte");
        let button = ui.banner.rect();
        tap(&mut ui, 180.0, button.y + button.h - 30.0);
        assert_eq!((ui.current, ui.header.title.as_str()), (Some(3), "Rustine"));
        assert_eq!(ui.alerts.unread(), 0);

        let mut ui = self::ui()?;
        ui.cover = Some(Cover::Arrival(Arrival::new(22, &release(22).news)));
        sizes(&mut ui, "version-arrivee");
        assert_eq!(pixel(&ui, 5.0, 5.0), pixel(&ui, 5.0, 600.0));
        // « Continuer ».
        tap(&mut ui, 180.0, 740.0);
        assert!(ui.cover.is_none());

        ui.phone.updates = crate::updates::tests::failed();
        ui.announce_version();
        assert!(ui.dialog.is_some());
        capture(&mut ui, "version-revenue");
        // « Journal ».
        tap(&mut ui, 90.0, 740.0);
        assert_eq!(ui.current, Some(2));
        Ok(())
    }

    #[test]
    fn wifi_screens_fit() -> Result<(), &'static str> {
        use crate::wifi::tests::{joining, panel, refusal};
        use appli::theme::Size;
        use commun::wifi::{Phase, Step};
        for (size, suffix) in [(Size::Normal, ""), (Size::Largest, "-grand")] {
            let shown = |panel| -> Result<Ui, &'static str> {
                let mut ui = ui()?;
                ui.phone.set_preferences(Preferences {
                    size,
                    ..ui.phone.preferences()
                });
                ui.apps = vec![Box::new(Settings::with_wifi(panel))];
                ui.current = Some(0);
                Ok(ui)
            };
            for (phase, name) in [
                (Phase::Connected, "connecte"),
                (Phase::Connecting, "en-cours"),
                (Phase::Off, "eteint"),
            ] {
                capture(&mut shown(panel(phase))?, &format!("wifi-{name}{suffix}"));
            }
            let mut busy = panel(Phase::On);
            busy.join_second(joining(Step::Password));
            capture(&mut shown(busy)?, &format!("wifi-etapes{suffix}"));
            let mut refused = panel(Phase::On);
            refused.join_second(joining(Step::Password));
            refused.join_second(joining(Step::Password));
            refused.receive(Some(refusal()));
            let mut ui = shown(refused)?;
            capture(&mut ui, &format!("wifi-refus{suffix}"));
            assert_eq!(ui.header.title, "Mot de passe");
            // « Cacher ».
            tap(&mut ui, 300.0, 160.0);
            capture(&mut ui, &format!("wifi-mot-de-passe{suffix}"));
        }
        let mut ui = ui()?;
        ui.apps = vec![Box::new(Settings::with_wifi(panel(Phase::Connected)))];
        ui.current = Some(0);
        tap(&mut ui, 100.0, 240.0);
        capture(&mut ui, "wifi-reseau");
        tap(&mut ui, 180.0, 740.0);
        capture(&mut ui, "wifi-oublier");
        Ok(())
    }

    /// Une appli du genre du minuteur, qui note ce qu'on lui fait.
    #[derive(Default)]
    struct Busy {
        listens: Rc<Cell<bool>>,
        media: Rc<Cell<Media>>,
        loss: &'static str,
        needs: Needs,
        running: bool,
        touches: std::rc::Rc<std::cell::RefCell<Vec<Phase>>>,
        requests: Vec<Request>,
        package: Option<Package>,
        access: std::rc::Rc<std::cell::Cell<Rights>>,
        outcome: std::rc::Rc<std::cell::Cell<Option<Outcome>>>,
    }

    impl App for Busy {
        fn name(&self) -> &str {
            let package = self.package.as_ref();
            package.map_or("Horloge", |package| &package.name)
        }
        fn package(&self) -> Option<&Package> {
            self.package.as_ref()
        }
        fn set_access(&mut self, rights: Rights) {
            self.access.set(rights);
        }
        fn media(&self) -> Media {
            self.media.get()
        }
        fn listens(&self) -> bool {
            self.listens.get()
        }
        fn voice(&self) -> Option<std::fs::File> {
            std::fs::OpenOptions::new()
                .write(true)
                .open("/dev/null")
                .ok()
        }
        fn deafen(&mut self) {
            self.listens.set(false);
        }
        fn set_playing(&mut self, play: bool) {
            self.media
                .set(if play { Media::Playing } else { Media::Paused });
        }
        fn packages_changed(&mut self, outcome: Outcome) {
            self.outcome.set(Some(outcome));
        }
        fn icon(&self) -> icons::Icon {
            let package = self.package.as_ref();
            package.map_or(icons::BATTERY, |package| package.icon.clone())
        }
        fn activity(&self) -> Option<Activity> {
            self.running.then(|| Activity {
                name: "Minuteur".to_owned(),
                detail: "Encore 4 minutes".to_owned(),
                loss: self.loss.to_owned(),
            })
        }
        fn needs(&self) -> Needs {
            self.needs
        }
        fn kept(&self) -> String {
            "Tes réglages sont gardés.".to_owned()
        }
        fn quit(&mut self) {
            self.running = false;
        }
        fn touch(&mut self, touch: Touch, _phone: &mut Phone) {
            self.touches.borrow_mut().push(touch.phase);
        }
        fn draw(&mut self, _canvas: &mut Canvas, _phone: &Phone, _full: bool) {}
        fn take_requests(&mut self) -> Vec<Request> {
            std::mem::take(&mut self.requests)
        }
    }

    fn slide(ui: &mut Ui, from: Point, to: Point) {
        ui.draw();
        ui.finger(0, Some(from));
        ui.finger(
            0,
            Some(at(f32::midpoint(from.x, to.x), f32::midpoint(from.y, to.y))),
        );
        ui.finger(0, Some(to));
        ui.draw();
        ui.finger(0, None);
        settle(ui);
    }

    fn sizes(ui: &mut Ui, name: &str) {
        use appli::theme::Size;
        capture(ui, name);
        let usual = ui.phone.preferences();
        for (colors, size, suffix) in [
            (Colors::Day, Size::Normal, "jour"),
            (Colors::Night, Size::Largest, "grand"),
        ] {
            ui.phone.set_preferences(Preferences {
                colors,
                size,
                ..usual
            });
            capture(ui, &format!("{name}-{suffix}"));
        }
        ui.phone.set_preferences(usual);
        ui.draw();
    }

    #[test]
    fn gestures_leave_the_app_and_taps_reach_it() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let touches = std::rc::Rc::default();
        let app = Busy {
            touches: std::rc::Rc::clone(&touches),
            ..Busy::default()
        };
        ui.apps.push(Box::new(app));
        ui.show_screen(Some(4));
        slide(&mut ui, at(4.0, 400.0), at(90.0, 410.0));
        assert_eq!(ui.current, None);
        ui.show_screen(Some(4));
        slide(&mut ui, at(180.0, 776.0), at(180.0, 690.0));
        assert_eq!(ui.current, None);
        assert!(touches.borrow().is_empty(), "l'appli n'a rien vu");

        // Un appui au bord, puis un doigt qui reste ou qui descend, sont pour l'appli.
        ui.show_screen(Some(4));
        tap(&mut ui, 4.0, 400.0);
        assert_eq!(*touches.borrow(), [Phase::Down, Phase::Move, Phase::Up]);
        touches.borrow_mut().clear();
        slide(&mut ui, at(4.0, 400.0), at(8.0, 500.0));
        assert_eq!(touches.borrow().last(), Some(&Phase::Up));
        touches.borrow_mut().clear();
        ui.finger(0, Some(at(4.0, 400.0)));
        std::thread::sleep(gesture::PATIENCE);
        ui.follow_held_fingers();
        assert_eq!(*touches.borrow(), [Phase::Down, Phase::Move]);
        ui.finger(0, None);
        assert_eq!(ui.current, Some(4));
        // Dessin garde tout l'écran.
        ui.show_screen(Some(0));
        slide(&mut ui, at(4.0, 400.0), at(200.0, 410.0));
        assert_eq!(ui.current, Some(0));
        Ok(())
    }

    #[test]
    fn the_shade_shows_settings_and_alerts() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.phone.wifi = Some(commun::wifi::State {
            phase: commun::wifi::Phase::Connected,
            current: Some(commun::wifi::Name(b"Chez Ferris".to_vec())),
            ..Default::default()
        });
        ui.show_screen(Some(3));
        slide(&mut ui, at(60.0, 10.0), at(60.0, 300.0));
        assert!(matches!(ui.cover, Some(Cover::Shade(_))));
        sizes(&mut ui, "volet-vide");
        // Sous le volet.
        tap(&mut ui, 180.0, 770.0);
        assert!(ui.cover.is_none());
        assert_eq!(ui.current, Some(3));

        ui.tell("a", icons::WIFI, "Wi-Fi perdu", "Le réseau ne répond plus");
        ui.tell(
            "b",
            icons::ALERT,
            "gomme",
            "Paquet refusé, détail au journal",
        );
        capture(&mut ui, "alerte-non-lue");
        assert_eq!(ui.alerts.unread(), 2);
        tap(&mut ui, 40.0, 10.0);
        assert!(matches!(ui.cover, Some(Cover::Shade(_))));
        assert_eq!(ui.alerts.unread(), 0);
        sizes(&mut ui, "volet");
        slide(&mut ui, at(180.0, 500.0), at(180.0, 380.0));
        assert!(ui.cover.is_none());
        Ok(())
    }

    #[test]
    fn the_mobile_page_tells_each_step() -> Result<(), &'static str> {
        use commun::modem::{Card, Network, Phase, State};

        let mut ui = ui()?;
        let states = [
            ("absent", None),
            ("eteint", Some(State::default())),
            (
                "reveil",
                Some(State {
                    phase: Phase::Starting,
                    ..State::default()
                }),
            ),
            (
                "reveille",
                Some(State {
                    phase: Phase::On,
                    card: Card::Absent,
                    version: Some("MOLY.ESSAI.V1".to_owned()),
                    ..State::default()
                }),
            ),
            (
                "connecte",
                Some(State {
                    phase: Phase::On,
                    card: Card::Ready,
                    network: Some(Network {
                        name: "Mobile du quai".to_owned(),
                        signal: 3,
                        kind: "4G".to_owned(),
                    }),
                    version: Some("MOLY.ESSAI.V1".to_owned()),
                    ..State::default()
                }),
            ),
            (
                "code",
                Some(State {
                    phase: Phase::On,
                    card: Card::Pin,
                    version: Some("MOLY.ESSAI.V1".to_owned()),
                    ..State::default()
                }),
            ),
            (
                "echec",
                Some(State {
                    problem: Some("La puce n'a pas démarré.".to_owned()),
                    ..State::default()
                }),
            ),
        ];
        ui.open_settings(Some(Place::Mobile));
        for (name, state) in states {
            ui.phone.modem = state;
            sizes(&mut ui, &format!("mobile-{name}"));
        }
        Ok(())
    }

    #[test]
    fn the_sim_card_asks_for_its_code() -> Result<(), &'static str> {
        use commun::modem::{Card, Check, Phase, State};

        let mut ui = ui()?;
        let state = |card, tries, check| {
            Some(State {
                phase: Phase::On,
                card,
                tries: Some(tries),
                check,
                ..State::default()
            })
        };
        ui.phone.modem = state(Card::Pin, 3, Check::None);
        ui.phone.status.mobile = phone::Antenna::Alone;
        ui.open_settings(Some(Place::Sim));
        sizes(&mut ui, "sim-code");
        ui.phone.modem = state(Card::Pin, 1, Check::Refused);
        sizes(&mut ui, "sim-erreur");
        ui.phone.modem = state(Card::Puk, 10, Check::Refused);
        sizes(&mut ui, "sim-bloquee");
        // « Taper le PUK », à droite.
        tap(&mut ui, 264.0, 744.0);
        sizes(&mut ui, "sim-puk");
        ui.phone.modem = state(Card::Ready, 3, Check::None);
        ui.phone.status.mobile = phone::Antenna::Found(3);
        ui.draw();
        ui.draw();
        assert_eq!(ui.header.title, "Réseau mobile");
        Ok(())
    }

    #[test]
    fn a_banner_waits_for_its_turn() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.show_screen(Some(3));
        let low = alert(
            &ui.phone,
            "batterie",
            icons::BATTERY,
            "Batterie faible",
            "14\u{a0}%".to_owned(),
        );
        ui.alerts
            .announce(low, "À brancher bientôt", Some(Remedy::Dim));
        // Le bandeau apparaît sous un doigt : il ne compte pas encore.
        tap(&mut ui, 180.0, 180.0);
        assert!(ui.alerts.banner().is_some());
        ui.show_screen(Some(3));
        sizes(&mut ui, "bandeau");
        ui.alerts.settle();
        ui.show_screen(Some(0));
        ui.draw();
        assert!(!ui.banner_shown, "Dessin garde tout l'écran");
        ui.show_screen(Some(3));
        slide(&mut ui, at(150.0, 130.0), at(150.0, 96.0));
        assert!(ui.alerts.banner().is_none() && !ui.banner_shown);
        assert_eq!(ui.alerts.unread(), 1, "elle attend dans le volet");
        Ok(())
    }

    #[test]
    fn a_crash_is_explained() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.apps.push(Box::new(Busy::default()));
        ui.show_screen(Some(4));
        ui.crashed(4, false);
        assert_eq!(ui.current, None);
        sizes(&mut ui, "plantage");
        // « Relancer », puis un second plantage : il n'est plus proposé.
        tap(&mut ui, 270.0, 740.0);
        assert_eq!(ui.current, Some(4));
        ui.crashed(4, false);
        sizes(&mut ui, "plantage-encore");
        assert_eq!(ui.dialog.as_ref().map(|(_, deeds)| deeds.len()), Some(1));
        tap(&mut ui, 180.0, 740.0);
        assert!(ui.dialog.is_none());
        // Cachée, elle n'interrompt personne.
        ui.crashed(4, true);
        assert!(ui.dialog.is_none());
        assert_eq!(ui.alerts.unread(), 1);
        Ok(())
    }

    #[test]
    fn closing_an_app_asks_first() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let app = Busy {
            running: true,
            loss: "Le minuteur sera arrêté.",
            ..Busy::default()
        };
        ui.apps.insert(0, Box::new(app));
        ui.ask_to_close(0);
        sizes(&mut ui, "fermer");
        assert_eq!(ui.current, None);
        tap(&mut ui, 90.0, 740.0);
        assert!(ui.apps.first().is_some_and(|app| app.is_running()));
        ui.ask_to_close(0);
        tap(&mut ui, 270.0, 740.0);
        assert!(ui.apps.first().is_some_and(|app| !app.is_running()));
        assert_eq!(ui.current, None);
        Ok(())
    }

    #[test]
    fn a_resting_phone_locks_and_opens_where_it_was() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let ago = |seconds| Instant::now().checked_sub(Duration::from_secs(seconds));
        ui.apps.push(Box::new(Busy {
            running: true,
            ..Busy::default()
        }));
        ui.show_screen(Some(3));
        ui.draw();
        ui.used_at = ago(55).unwrap_or(ui.used_at);
        ui.rest();
        assert!(ui.phone.stop_signal(), "l'écran s'assombrit d'abord");
        ui.rest();
        // Le toucher qui le retient n'atteint pas l'appli.
        ui.handle(Event::Touch {
            finger: 0,
            x: 32_768,
            y: 21_500,
        });
        ui.handle(Event::Release { finger: 0 });
        ui.draw();
        assert_eq!(ui.header.title, "Réglages");
        assert!(!ui.phone.is_asleep());
        ui.used_at = ago(61).unwrap_or(ui.used_at);
        ui.rest();
        assert!(ui.phone.is_asleep());
        ui.toggle_screen();
        sizes(&mut ui, "verrou");
        tap(&mut ui, 180.0, 300.0);
        assert!(ui.cover.is_some());
        slide(&mut ui, at(180.0, 700.0), at(180.0, 500.0));
        assert!(ui.cover.is_none());
        assert_eq!(ui.current, Some(3));
        Ok(())
    }

    #[test]
    fn a_listening_app_is_always_shown() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let (first, second) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(false)));
        for (id, listens) in [("dictaphone", &first), ("curieuse", &second)] {
            ui.apps.push(Box::new(Busy {
                listens: Rc::clone(listens),
                package: Some(Package::invented(id, id)),
                ..Busy::default()
            }));
        }
        ui.follow_voice();
        assert!(ui.phone.status.microphone);
        assert!(ui.top_changed);
        capture(&mut ui, "micro");
        ui.fall_asleep();
        ui.toggle_screen();
        capture(&mut ui, "verrou-micro");
        // Sans carte son ici, l'écoute s'arrête d'elle-même, et l'appli le sait.
        let start = Instant::now();
        while first.get() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
            ui.follow_voice();
        }
        assert!(!first.get());
        assert!(!ui.phone.status.microphone);
        Ok(())
    }

    #[test]
    fn one_app_plays_and_the_lock_screen_pauses_it() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let (radio, music) = (Rc::new(Cell::default()), Rc::new(Cell::default()));
        for (id, media) in [("radio", &radio), ("musique", &music)] {
            ui.apps.push(Box::new(Busy {
                media: Rc::clone(media),
                running: true,
                package: Some(Package::invented(id, id)),
                ..Busy::default()
            }));
        }
        radio.set(Media::Playing);
        ui.follow_media();
        assert_eq!(ui.heard.as_deref(), Some("radio"));
        music.set(Media::Playing);
        ui.follow_media();
        ui.follow_media();
        assert_eq!(ui.heard.as_deref(), Some("musique"));
        assert_eq!((radio.get(), music.get()), (Media::Paused, Media::Playing));
        radio.set(Media::Off);

        ui.fall_asleep();
        ui.toggle_screen();
        capture(&mut ui, "verrou-musique");
        let row = (0..780_u16)
            .map(|y| at(308.0, f32::from(y)))
            .find(|p| p.y > 200.0 && pixel(&ui, p.x, p.y) == Some(theme::SURFACE_HIGH.rgb(false)))
            .ok_or("pas de bouton")?;
        // Glisser depuis le bouton ouvre, et ne met rien en pause.
        slide(&mut ui, row, at(row.x, row.y - 120.0));
        assert!(ui.cover.is_none());
        assert_eq!(music.get(), Media::Playing);
        ui.fall_asleep();
        ui.toggle_screen();
        tap(&mut ui, row.x, row.y + 20.0);
        assert_eq!(music.get(), Media::Paused);
        ui.follow_media();
        assert_eq!(ui.heard, None);
        capture(&mut ui, "verrou-musique-pause");
        tap(&mut ui, row.x, row.y + 20.0);
        assert_eq!(music.get(), Media::Playing);
        assert!(ui.cover.is_some());
        Ok(())
    }

    #[test]
    fn a_new_phone_says_welcome_and_gives_a_tip() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.cover = Some(Cover::Welcome(Welcome::default()));
        sizes(&mut ui, "bienvenue");
        ui.phone.set_preferences(Preferences {
            tip_seen: false,
            ..ui.phone.preferences()
        });
        ui.show_screen(Some(3));
        sizes(&mut ui, "conseil");
        assert!(ui.banner_shown);
        slide(&mut ui, at(4.0, 300.0), at(90.0, 300.0));
        assert!(ui.phone.preferences().tip_seen && ui.current.is_none());
        Ok(())
    }

    #[test]
    fn brightness_and_alarms_take_the_header() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let press = Event::Button {
            button: Button::VolumeUp,
            pressed: true,
        };
        ui.handle(press);
        capture(&mut ui, "luminosite-accueil");
        ui.apps.push(Box::new(Busy {
            needs: Needs {
                alarm: true,
                ..Needs::default()
            },
            ..Busy::default()
        }));
        ui.show_screen(Some(3));
        sizes(&mut ui, "luminosite");
        ui.level_until = Some(Instant::now());
        ui.tick();
        ui.draw();
        assert_eq!(ui.level_until, None);
        ui.show_screen(Some(4));
        sizes(&mut ui, "alarme");
        // Ni flèche ni gestes.
        tap(&mut ui, 24.0, 60.0);
        slide(&mut ui, at(4.0, 400.0), at(90.0, 400.0));
        assert_eq!(ui.current, Some(4));
        Ok(())
    }

    #[test]
    fn home_leads_to_every_app() -> Result<(), &'static str> {
        let (mut ui, launcher) = full()?;
        sizes(&mut ui, "accueil-9");
        assert_eq!(placed(&ui).first(), Some(&"Musique"));
        assert_eq!(placed(&ui).get(8), Some(&"Réglages"));
        // Le doigt qui monte amène la liste, même posé sur une appli.
        ui.finger(0, Some(at(60.0, 600.0)));
        ui.finger(0, Some(at(60.0, 400.0)));
        capture(&mut ui, "accueil-monte");
        ui.finger(0, None);
        settle(&mut ui);
        assert_eq!(ui.current, Some(launcher));
        tap(&mut ui, 24.0, 60.0);
        assert_eq!(ui.current, None);
        tap(&mut ui, 180.0, 736.0);
        assert_eq!(ui.current, Some(launcher));
        sizes(&mut ui, "applis");
        // Chercher : le clavier ne vient que si on touche le champ.
        tap(&mut ui, 180.0, 736.0);
        sizes(&mut ui, "chercher-vide");
        for (x, y) in [(125.0, 592.0), (90.0, 592.0)] {
            tap(&mut ui, x, y);
        }
        sizes(&mut ui, "chercher");
        // Deux lettres d'un réglage, puis Entrée ouvre le premier résultat.
        for (x, y) in [
            (332.0, 696.0),
            (332.0, 696.0),
            (54.0, 696.0),
            (270.0, 592.0),
        ] {
            tap(&mut ui, x, y);
        }
        capture(&mut ui, "chercher-reglage");
        tap(&mut ui, 322.0, 748.0);
        assert_eq!(ui.header.title, "Wi-Fi");
        tap(&mut ui, 24.0, 60.0);
        assert_eq!(ui.current, None);
        Ok(())
    }

    #[test]
    fn home_is_arranged_by_finger() -> Result<(), &'static str> {
        let (mut ui, launcher) = full()?;
        hold(&mut ui, 66.0, 412.0);
        sizes(&mut ui, "feuille");
        assert!(ui.dialog.is_some() && ui.current.is_none());
        // « Ranger l'accueil », puis la flèche ramène à l'accueil.
        tap(&mut ui, 180.0, 620.0);
        assert_eq!(ui.header.title, "Ranger");
        tap(&mut ui, 24.0, 60.0);
        assert_eq!(ui.current, None);
        // « Retirer de l'accueil ».
        hold(&mut ui, 66.0, 412.0);
        tap(&mut ui, 180.0, 680.0);
        assert!(ui.dialog.is_none() && !placed(&ui).contains(&"Musique"));
        ui.phone.desk.pin("musique");
        assert_eq!(placed(&ui).first(), Some(&"Musique"));
        ui.show_screen(Some(launcher));
        hold(&mut ui, 60.0, 145.0);
        sizes(&mut ui, "feuille-liste");
        assert!(ui.dialog.is_some());
        ui.dialog = None;
        ui.show_screen(Some(launcher));
        if let Some(app) = ui.shown_app() {
            app.go_to(Place::Arrange);
        }
        sizes(&mut ui, "ranger");
        ui.finger(0, Some(at(66.0, 310.0)));
        ui.finger(0, Some(at(190.0, 440.0)));
        capture(&mut ui, "ranger-tient");
        ui.finger(0, None);
        // Les deux applis échangent leurs places.
        let now = placed(&ui);
        assert_eq!(
            (now.first(), now.get(4)),
            (Some(&"Listes"), Some(&"Musique"))
        );
        // Ou en deux appuis : Radio va à la dernière place.
        tap(&mut ui, 180.0, 310.0);
        capture(&mut ui, "ranger-choisie");
        tap(&mut ui, 294.0, 628.0);
        let now = placed(&ui);
        assert_eq!((now.get(1), now.last()), (Some(&"-"), Some(&"Radio")));
        // Lâchée en bas, elle quitte l'accueil.
        slide(&mut ui, at(294.0, 628.0), at(180.0, 736.0));
        assert!(!placed(&ui).contains(&"Radio"));
        // « Fini ».
        tap(&mut ui, 330.0, 60.0);
        ui.serve_requests();
        assert_eq!(ui.current, None);
        capture(&mut ui, "accueil-trous");
        Ok(())
    }

    #[test]
    fn kept_pictures_follow_the_theme() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.show_screen(Some(3));
        ui.draw();
        ui.glide(Ending::Home);
        settle(&mut ui);
        let day = Preferences {
            colors: Colors::Day,
            ..ui.phone.preferences()
        };
        ui.phone.set_preferences(day);
        ui.draw();
        assert_eq!(ui.recents.outdated(ui.canvas.look()), ["Réglages"]);
        ui.glide(Ending::Switch);
        settle(&mut ui);
        assert_eq!(ui.recents.outdated(ui.canvas.look()).len(), 0);
        capture(&mut ui, "selecteur-change");
        Ok(())
    }

    #[test]
    fn a_kept_picture_has_no_pressed_button() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.show_screen(Some(3));
        ui.draw();
        // La flèche est enfoncée quand l'appli se ferme.
        ui.finger(0, Some(at(24.0, 60.0)));
        ui.draw();
        assert_eq!(pixel(&ui, 10.0, 60.0), Some(theme::TEXT.rgb(false)));
        ui.finger(0, None);
        let layer = ui.motion.take().map(|(motion, _)| motion.layer);
        ui.canvas.swap(&mut layer.ok_or("pas de mouvement")?);
        assert_eq!(pixel(&ui, 10.0, 60.0), Some(theme::BACKGROUND.rgb(false)));
        Ok(())
    }

    #[test]
    fn screens_follow_the_finger() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let hold = |ui: &mut Ui, from: Point, to: Point, name: &str| {
            ui.draw();
            ui.finger(0, Some(from));
            ui.finger(0, Some(to));
            capture(ui, name);
            assert!(ui.motion.is_some(), "{name}");
        };
        // Un geste repris ne fait rien.
        ui.show_screen(Some(3));
        hold(&mut ui, at(4.0, 400.0), at(150.0, 400.0), "suit-retour");
        assert_eq!(ui.current, Some(3));
        ui.finger(0, Some(at(30.0, 400.0)));
        ui.finger(0, None);
        settle(&mut ui);
        assert_eq!(
            (ui.current, ui.header.title.as_str()),
            (Some(3), "Réglages")
        );
        hold(&mut ui, at(180.0, 776.0), at(180.0, 500.0), "suit-accueil");
        ui.finger(0, None);
        assert_eq!(ui.current, None);
        assert!(ui.motion.is_some(), "l'écran finit de partir");
        // Un doigt posé pendant la fin du mouvement compte tout de suite.
        ui.finger(0, Some(at(66.0, 624.0)));
        ui.finger(0, None);
        assert_eq!(ui.current, Some(3));
        capture(&mut ui, "suit-ouverture");
        ui.show_screen(Some(3));
        ui.draw();
        hold(&mut ui, at(60.0, 10.0), at(60.0, 200.0), "suit-volet");
        ui.finger(0, None);
        settle(&mut ui);
        assert!(matches!(ui.cover, Some(Cover::Shade(_))));
        hold(
            &mut ui,
            at(180.0, 280.0),
            at(180.0, 180.0),
            "suit-volet-ferme",
        );
        ui.finger(0, None);
        settle(&mut ui);
        assert!(ui.cover.is_none());
        ui.fall_asleep();
        ui.toggle_screen();
        hold(&mut ui, at(180.0, 700.0), at(180.0, 400.0), "suit-verrou");
        ui.finger(0, None);
        settle(&mut ui);
        assert_eq!((ui.cover.is_none(), ui.current), (true, Some(3)));
        // Un écran intérieur : la page d'avant n'est connue qu'après.
        tap(&mut ui, 90.0, 364.0);
        hold(&mut ui, at(4.0, 400.0), at(150.0, 400.0), "suit-interieur");
        ui.finger(0, None);
        capture(&mut ui, "suit-interieur-fin");
        settle(&mut ui);
        assert_eq!(
            (ui.current, ui.header.title.as_str()),
            (Some(3), "Réglages")
        );
        Ok(())
    }

    #[test]
    fn open_apps_can_be_chosen_and_closed() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.apps.push(Box::new(Busy {
            running: true,
            loss: "Le minuteur sera arrêté.",
            ..Busy::default()
        }));
        let open = |ui: &Ui| matches!(ui.cover, Some(Cover::Switcher(_)));
        // Depuis l'accueil, encore vide.
        slide(&mut ui, at(180.0, 776.0), at(180.0, 600.0));
        assert!(open(&ui));
        sizes(&mut ui, "selecteur-vide");
        tap(&mut ui, 180.0, 740.0);
        assert!(ui.cover.is_none());

        for index in [4, 3, 0] {
            ui.show_screen(Some(index));
            ui.draw();
            ui.glide(Ending::Home);
            settle(&mut ui);
        }
        ui.show_screen(Some(3));
        ui.draw();
        // Le doigt s'arrête en chemin : les applis ouvertes apparaissent dessous.
        ui.finger(0, Some(at(180.0, 776.0)));
        ui.finger(0, Some(at(180.0, 500.0)));
        std::thread::sleep(Duration::from_millis(260));
        ui.follow_held_fingers();
        capture(&mut ui, "suit-selecteur");
        ui.finger(0, None);
        settle(&mut ui);
        assert!(open(&ui));
        assert_eq!(ui.current, None);
        sizes(&mut ui, "selecteur");

        // Réglages, Dessin, puis Horloge en dessous. La croix de Dessin le ferme.
        tap(&mut ui, 320.0, 336.0);
        assert!(open(&ui));
        assert_eq!(ui.recents.count(), 2);
        // Horloge perdrait son minuteur : il faut confirmer.
        tap(&mut ui, 320.0, 336.0);
        assert!(ui.dialog.is_some());
        capture(&mut ui, "selecteur-fermer");
        tap(&mut ui, 90.0, 740.0);
        assert!(open(&ui), "annulé");
        tap(&mut ui, 90.0, 200.0);
        assert_eq!(ui.current, Some(3));

        // Le volet y mène aussi, sans geste.
        slide(&mut ui, at(60.0, 10.0), at(60.0, 300.0));
        capture(&mut ui, "volet-applis");
        tap(&mut ui, 180.0, 156.0);
        assert!(open(&ui));
        slide(&mut ui, at(180.0, 776.0), at(180.0, 600.0));
        assert!(ui.cover.is_none() && ui.current.is_none());
        Ok(())
    }

    /// Tape sur le clavier de chiffres. `!` valide, `<` efface.
    fn dial(ui: &mut Ui, keys: &str) {
        for key in keys.chars() {
            let index = "123456789<0!".find(key).unwrap_or(0);
            let (column, row) = (fraction_of(index % 3), fraction_of(index / 3));
            tap(ui, 68.0 + 112.0 * column, 516.0 + 72.0 * row);
        }
    }

    fn fraction_of(n: usize) -> f32 {
        u8::try_from(n).map_or(0.0, f32::from)
    }

    #[test]
    fn a_code_guards_the_phone() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.show_screen(Some(3));
        // « Code », puis « Choisir un code ».
        tap(&mut ui, 90.0, 524.0);
        sizes(&mut ui, "code-aucun");
        tap(&mut ui, 180.0, 740.0);
        sizes(&mut ui, "code-nouveau");
        dial(&mut ui, "258!");
        assert!(ui.phone.code().is_none(), "trop court");
        dial(&mut ui, "0!2589!");
        capture(&mut ui, "code-different");
        assert!(ui.phone.code().is_none());
        dial(&mut ui, "2580!2580!");
        assert!(ui.phone.code().is_some());
        sizes(&mut ui, "code-active");

        ui.fall_asleep();
        ui.toggle_screen();
        slide(&mut ui, at(180.0, 700.0), at(180.0, 500.0));
        assert!(matches!(ui.cover, Some(Cover::Code(_))));
        dial(&mut ui, "1111!25");
        sizes(&mut ui, "code-faux");
        assert!(ui.locked);
        // Un appui sur Power puis un retour ne contournent rien.
        ui.fall_asleep();
        ui.toggle_screen();
        slide(&mut ui, at(180.0, 700.0), at(180.0, 500.0));
        dial(&mut ui, "2580!");
        assert!(!ui.locked && ui.cover.is_none());
        assert_eq!(ui.current, Some(3));
        Ok(())
    }

    #[test]
    fn an_alarm_rings_but_opens_nothing() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let code = crate::code::Code::new("2580").map_err(|_| "hasard")?;
        ui.phone.set_code(Some(code)).map_err(|_| "disque")?;
        let mut added = Package::invented("intrus", "Intrus");
        added.program = PathBuf::from("/data/applis/intrus/appli");
        for package in [Package::invented("horloge", "Horloge"), added] {
            ui.apps.push(Box::new(Busy {
                package: Some(package),
                needs: Needs {
                    alarm: true,
                    ..Needs::default()
                },
                ..Busy::default()
            }));
        }
        ui.fall_asleep();
        ui.bring_forward(4);
        ui.keep_locked();
        assert!(ui.cover.is_none(), "l'alarme se voit");
        // Une appli ajoutée peut se dire alarme, mais ne passe pas devant le code.
        ui.bring_forward(5);
        ui.keep_locked();
        assert!(matches!(ui.cover, Some(Cover::Lock(_))));
        ui.bring_forward(4);
        assert!(ui.cover.is_none());
        // Une fois arrêtée, ou si une autre appli arrive, le code revient.
        ui.bring_forward(3);
        ui.keep_locked();
        assert!(matches!(ui.cover, Some(Cover::Lock(_))));
        for _ in 0..5 {
            assert!(!ui.phone.try_code("0000"));
        }
        assert!(!ui.phone.try_code("2580"), "il faut attendre");
        ui.cover = ui.under_lock();
        ui.redraw = true;
        capture(&mut ui, "code-attente");
        Ok(())
    }

    /// Une interface avec l'appli Réveil, et un réveil qui doit sonner maintenant.
    fn sleeper() -> Result<Ui, &'static str> {
        let mut ui = ui()?;
        ui.apps.push(Box::new(Busy {
            package: Some(Package::invented(ALARMS, "Réveil")),
            ..Busy::default()
        }));
        let alarm = appli::alarm::Alarm {
            once: now(),
            ..Default::default()
        };
        ui.phone.alarms.set(vec![alarm], now() - 60);
        Ok(ui)
    }

    #[test]
    fn a_ringing_alarm_covers_everything_until_it_is_answered() -> Result<(), &'static str> {
        let mut ui = sleeper()?;
        let code = crate::code::Code::new("2580").map_err(|_| "hasard")?;
        ui.phone.set_code(Some(code)).map_err(|_| "disque")?;
        ui.fall_asleep();
        ui.follow_alarms();
        ui.keep_locked();
        assert!(!ui.phone.is_asleep() && matches!(ui.cover, Some(Cover::Alarm)));
        capture(&mut ui, "reveil-sonne");
        // Rien ne le chasse : ni une appli, ni la veille, ni un appui trop rapide.
        ui.show_screen(None);
        ui.follow_alarms();
        ui.used_at = ui.used_at.checked_sub(AWAKE).ok_or("horloge trop jeune")?;
        ui.rest();
        tap(&mut ui, 180.0, 720.0);
        assert!(!ui.phone.is_asleep() && matches!(ui.cover, Some(Cover::Alarm)));

        if let Some((ringing, _)) = &mut ui.ringing {
            ringing.settle();
        }
        tap(&mut ui, 180.0, 644.0);
        assert!(ui.ringing.is_none() && ui.phone.is_asleep());
        ui.phone.alarms.forget_snooze();

        let mut ui = sleeper()?;
        ui.fall_asleep();
        ui.follow_alarms();
        // Power : encore dix minutes, et l'écran verrouillé le dit.
        for pressed in [true, false] {
            let button = Button::Power;
            ui.handle(Event::Button { button, pressed });
        }
        assert!(ui.ringing.is_none() && ui.phone.is_asleep());
        assert!(ui.phone.alarms.snoozed().is_some_and(|at| at > now() + 590));
        ui.toggle_screen();
        capture(&mut ui, "reveil-repousse");
        ui.ask_how_to_stop();
        capture(&mut ui, "reveil-arret");

        // « Arrêter » ne montre rien de ce que le code protège.
        let mut ui = sleeper()?;
        ui.phone.set_code(Some(code)).map_err(|_| "disque")?;
        ui.fall_asleep();
        ui.follow_alarms();
        ui.end_ringing(Some(ringing::Answer::Stop));
        assert!(ui.locked && matches!(ui.cover, Some(Cover::Lock(_))));
        ui.follow_alarms();
        assert!(ui.ringing.is_none());
        Ok(())
    }

    #[test]
    fn an_alarm_gives_the_screen_back() -> Result<(), &'static str> {
        let mut ui = sleeper()?;
        ui.show_screen(Some(3));
        ui.follow_alarms();
        ui.end_ringing(Some(ringing::Answer::Snooze));
        assert!(ui.cover.is_none() && !ui.phone.is_asleep());
        assert_eq!(ui.current, Some(3));
        // Une autre appli n'a pas le droit de faire sonner le téléphone.
        assert!(ui.keeps_alarms(4) && !ui.keeps_alarms(3));
        Ok(())
    }

    #[test]
    fn only_the_store_can_change_apps() -> Result<(), &'static str> {
        use crate::store::tests::{archive, wanted};
        let mut ui = ui()?;
        let outcome = std::rc::Rc::default();
        let busy = |id| Busy {
            package: Some(Package::invented(id, "Horloge")),
            outcome: std::rc::Rc::clone(&outcome),
            ..Busy::default()
        };
        ui.apps.push(Box::new(busy("curieuse")));
        ui.apps.push(Box::new(busy(STORE)));
        let ask = |ui: &mut Ui, index, order| {
            ui.show_screen(Some(index));
            ui.serve_store(index, order);
        };
        ask(&mut ui, 4, Order::Ask(wanted(false)));
        assert_eq!((outcome.get(), ui.dialog.is_some()), (None, false));
        // Une appli livrée avec Rustine ne se retire pas.
        ask(&mut ui, 5, Order::Remove("curieuse".to_owned()));
        assert_eq!(outcome.take(), Some(Outcome::Failed));
        // Caché, il n'obtient pas la question.
        ui.show_screen(None);
        ui.serve_store(5, Order::Ask(wanted(false)));
        assert_eq!(outcome.take(), Some(Outcome::Declined));

        ask(&mut ui, 5, Order::Ask(wanted(false)));
        sizes(&mut ui, "installer-magasin");
        // « Annuler », puis « Installer ».
        tap(&mut ui, 90.0, 740.0);
        assert_eq!(outcome.take(), Some(Outcome::Declined));
        ask(&mut ui, 5, Order::Ask(wanted(false)));
        tap(&mut ui, 270.0, 740.0);
        assert_eq!(outcome.take(), Some(Outcome::Agreed));
        assert_eq!(ui.agreed, Some(wanted(false)));
        // Personne ne prend le nom des Réglages.
        let impostor = Wanted {
            name: "Réglages".to_owned(),
            ..wanted(false)
        };
        ask(&mut ui, 5, Order::Ask(impostor));
        assert_eq!(outcome.take(), Some(Outcome::Failed));
        // Une question chassée est un non.
        ask(&mut ui, 5, Order::Ask(wanted(false)));
        ui.dialog = None;
        ui.change_apps();
        assert_eq!(outcome.take(), Some(Outcome::Declined));

        let web = "https://example.org/applis/essai.rustine";
        let old = [Package::installed("essai", "Essai d'appli", web)];
        for (name, known) in [("installer-adresse", &[][..]), ("mettre-a-jour", &old)] {
            let found = archive("2", "").map_err(|_| "paquet")?;
            let (change, dialog) = store::install(found, web.to_owned(), None, known.iter())?;
            let dialog = dialog.ok_or("pas de question")?;
            ui.pose_plans(dialog, vec![Plan::Nothing, Plan::Change(change)]);
            sizes(&mut ui, name);
        }
        for (name, files) in [("retirer", 0), ("retirer-fichiers", 12)] {
            let (dialog, changes) = store::remove("essai", files, old.iter())?;
            let plans = changes.into_iter().map(|_| Plan::Nothing).collect();
            ui.pose_plans(dialog, plans);
            sizes(&mut ui, name);
        }
        Ok(())
    }

    #[test]
    fn an_app_asks_once_before_reaching_the_internet() -> Result<(), &'static str> {
        let mut ui = ui()?;
        let access = std::rc::Rc::default();
        let ask = || {
            Request::Access(
                Right::Internet,
                "Pour recevoir la météo de tes villes.".to_owned(),
            )
        };
        ui.apps.push(Box::new(Busy {
            package: Some(Package::invented("meteo", "Météo")),
            access: std::rc::Rc::clone(&access),
            requests: vec![ask()],
            ..Busy::default()
        }));
        // Cachée, elle n'obtient même pas la question.
        ui.serve_requests();
        assert!(ui.dialog.is_none());
        ui.show_screen(Some(4));
        ui.ask_access(4, Right::Internet, "Pour recevoir la météo de tes villes.");
        sizes(&mut ui, "internet-question");
        // « Refuser ».
        tap(&mut ui, 90.0, 740.0);
        assert!(ui.dialog.is_none());
        assert_eq!(access.get().internet, Access::Refused);
        ui.ask_access(4, Right::Internet, "Encore");
        assert!(ui.dialog.is_none(), "la question ne revient pas");
        // L'accès se change dans les réglages : « Accès à internet », puis l'interrupteur.
        tap(&mut ui, 24.0, 60.0);
        ui.show_screen(Some(3));
        tap(&mut ui, 265.0, 524.0);
        assert_eq!(ui.header.title, "Accès des applis");
        tap(&mut ui, 180.0, 130.0);
        sizes(&mut ui, "acces");
        ui.share_access();
        assert_eq!(access.get().internet, Access::Allowed);

        // Les fichiers reçus se demandent à part. Une appli du magasin ne fait que les lire.
        assert_eq!(access.get().files, Access::Unknown);
        ui.show_screen(Some(4));
        ui.ask_access(4, Right::Files, "Pour jouer ta musique.");
        sizes(&mut ui, "fichiers-question");
        // « Autoriser ».
        tap(&mut ui, 265.0, 740.0);
        let rights = access.get();
        assert_eq!((rights.files, rights.writes), (Access::Allowed, false));
        ui.show_screen(Some(3));
        sizes(&mut ui, "fichiers-reglages");
        Ok(())
    }
}

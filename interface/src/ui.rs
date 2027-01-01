//! Assemble les écrans, et donne à chacun les touchers et les boutons qui le concernent.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    dialog::{Answer, Dialog},
    icons,
    protocol::{Header, Sign},
    text,
    theme::{self, MARGIN},
    widgets::{Phase, Press, TOUCH, Touch},
};

use crate::{
    app::{App, BAR, Request, TOP},
    display::Display,
    external::External,
    home::Home,
    input::{Button, Event, FINGERS},
    log::log,
    packages::{self, Package},
    phone::{self, Phone, Stop},
};

/// Zone de la flèche retour, dans l'en-tête. Elle déborde vers les bords de l'écran.
const BACK: Rect = Rect::new(0.0, BAR, 56.0, 56.0);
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

/// À qui appartient un doigt, décidé quand il se pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Dialog,
    /// La flèche ou l'action de l'en-tête.
    Header,
    /// L'accueil, ou l'appli de ce numéro.
    Screen(Option<usize>),
}

/// Toute l'interface.
pub struct Ui {
    canvas: Canvas,
    display: Option<Display>,
    /// Dernière erreur d'écran, pour ne pas la répéter.
    display_error: String,
    phone: Phone,
    apps: Vec<Box<dyn App>>,
    home: Home,
    /// Appli affichée, ou l'accueil.
    current: Option<usize>,
    /// Question posée, et ce que fait chaque réponse. Rien, pour un refus.
    dialog: Option<(Dialog, Vec<Option<Stop>>)>,
    /// Élément pressé dans l'en-tête : 0 pour la flèche, 1 pour l'action.
    press: Press,
    /// En-tête affiché, et place de son action.
    header: Header,
    action: Rect,
    /// Applis installées lors de la dernière recherche, et prochaine recherche.
    installed: Vec<(PathBuf, Option<SystemTime>)>,
    refresh_at: Instant,
    fingers: [Option<(Target, Point)>; FINGERS],
    /// Début de l'appui sur Power, et vrai si l'appui long a déjà agi.
    power: Option<(Instant, bool)>,
    /// Le logo reste affiché jusque-là.
    logo_until: Option<Instant>,
    /// L'arrêt est demandé : plus rien ne répond.
    stopping: bool,
    redraw: bool,
    /// La barre d'état ou l'en-tête est à redessiner.
    top_changed: bool,
}

impl Ui {
    pub fn new(apps: Vec<Box<dyn App>>, phone: Phone) -> Result<Self, &'static str> {
        Ok(Self {
            canvas: Canvas::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1)?,
            display: None,
            display_error: String::new(),
            phone,
            apps,
            home: Home::default(),
            current: None,
            dialog: None,
            press: Press::default(),
            header: Header::default(),
            action: Rect::default(),
            installed: Vec::new(),
            refresh_at: Instant::now(),
            fingers: [None; FINGERS],
            power: None,
            logo_until: None,
            stopping: false,
            redraw: true,
            top_changed: false,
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

    /// Ajoute les applis livrées avec Rustine, devant les autres.
    pub fn add_system_apps(&mut self) {
        let mut apps = self.externals(packages::list(Path::new(packages::SYSTEM)));
        // L'ordre de la maquette, puis les autres.
        let rank = |id: &str| {
            ["horloge", "bloc-notes", "snake"]
                .iter()
                .position(|x| *x == id)
        };
        apps.sort_by_key(|app| {
            let id = app.package().map(|package| package.id.as_str());
            id.and_then(rank).unwrap_or(usize::MAX)
        });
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
        if self.current.is_some() || self.dialog.is_some() || self.refresh_at > Instant::now() {
            return;
        }
        self.refresh_at = Instant::now() + REFRESH;
        packages::install_waiting(folder);
        let stamp = packages::stamp(folder);
        if stamp == self.installed {
            return;
        }
        self.installed = stamp;
        let mut found = packages::list(folder);
        // Une appli installée remplace celle du système qui a le même identifiant.
        self.apps.retain(|app| {
            app.package().is_none_or(|old| {
                if let Some(index) = found.iter().position(|new| new == old) {
                    found.remove(index);
                    return true;
                }
                let replaced = found.iter().any(|new| new.id == old.id);
                old.program.starts_with(packages::SYSTEM) && !replaced
            })
        });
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
        self.fingers = [None; FINGERS];
        self.home = Home::default();
        self.redraw = true;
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
                    Request::Home if self.current == Some(index) => self.show_screen(None),
                    Request::Home => {}
                    Request::Forward => self.bring_forward(index),
                }
            }
        }
    }

    fn bring_forward(&mut self, index: usize) {
        if self.stopping || self.logo_until.is_some() {
            return;
        }
        self.dialog = None;
        if self.current == Some(index) {
            if let Some(app) = self.apps.get_mut(index) {
                app.wake();
            }
        } else {
            self.show_screen(Some(index));
        }
        if self.phone.is_asleep() {
            self.redraw = true;
            self.draw();
            self.phone.wake();
        }
        self.phone.flash();
    }

    /// Temps restant avant la prochaine action prévue, au plus `idle`.
    pub fn timeout(&self, idle: Duration) -> Duration {
        let power = self.power.map(|(since, long)| {
            let limit = if long { FORCED_STOP } else { LONG_PRESS };
            since + limit
        });
        let apps = self.apps.iter().filter_map(|app| app.deadline());
        let now = Instant::now();
        apps.chain(power)
            .chain(self.logo_until)
            .map(|when| when.saturating_duration_since(now))
            .fold(idle, Duration::min)
    }

    /// À appeler après chaque attente : heure, répétitions et appui long.
    pub fn tick(&mut self) {
        self.top_changed |= self.phone.update();
        for app in &mut self.apps {
            app.tick();
        }
        self.serve_requests();
        self.refresh_apps(Path::new(packages::INSTALLED));
        if self.logo_until.is_some_and(|until| until <= Instant::now()) {
            self.logo_until = None;
            self.redraw = true;
        }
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

    pub fn handle(&mut self, event: Event) {
        if self.stopping {
            return;
        }
        self.phone.stop_flash();
        match event {
            Event::Touch { finger, x, y } => {
                let height = self.canvas.height();
                let at = at(fraction(x) * WIDTH, fraction(y) * height);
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
                    self.toggle_screen();
                }
            }
            Event::Button {
                button,
                pressed: true,
            } => self.phone.step_brightness(button == Button::VolumeUp),
            Event::Button { pressed: false, .. } => {}
        }
    }

    /// Suit un doigt, du moment où il se pose jusqu'au lever (`at` absent).
    fn finger(&mut self, finger: usize, at: Option<Point>) {
        if self.phone.is_asleep() || self.logo_until.is_some() {
            return;
        }
        let Some(slot) = self.fingers.get_mut(finger) else {
            return;
        };
        let (phase, target, at) = match (at, *slot) {
            (Some(at), None) => {
                let target = if self.dialog.is_some() {
                    Target::Dialog
                } else if self.current.is_some() && at.y < TOP {
                    Target::Header
                } else {
                    Target::Screen(self.current)
                };
                (Phase::Down, target, at)
            }
            (Some(at), Some((target, _))) => (Phase::Move, target, at),
            (None, Some((target, last))) => (Phase::Up, target, last),
            (None, None) => return,
        };
        *slot = (phase != Phase::Up).then_some((target, at));
        self.dispatch(target, Touch { finger, phase, at });
    }

    /// Un doigt posé sur un écran qui n'est plus affiché est ignoré.
    fn dispatch(&mut self, target: Target, touch: Touch) {
        match target {
            Target::Dialog => {
                let answer = self.dialog.as_mut().and_then(|(dialog, answers)| {
                    let chosen = dialog.touch(touch)?;
                    Some(answers.get(chosen).copied().flatten())
                });
                match answer {
                    Some(Some(stop)) => self.stop(stop),
                    Some(None) => {
                        self.dialog = None;
                        self.redraw = true;
                        if let Some(app) = self.shown_app() {
                            app.wake();
                        }
                    }
                    None => {}
                }
            }
            _ if self.dialog.is_some() => {}
            Target::Header => {
                let pressed = self.press.current();
                let chosen = self.press.handle(touch, &[BACK, self.action]);
                self.top_changed |= pressed != self.press.current();
                match (chosen, self.shown_app()) {
                    (Some(0), Some(app)) => {
                        if !app.back() {
                            self.show_screen(None);
                        }
                    }
                    (Some(_), Some(app)) => app.action(),
                    _ => {}
                }
            }
            Target::Screen(screen) if screen == self.current => match screen {
                None => {
                    if let Some(app) = self.home.touch(touch) {
                        self.show_screen(Some(app));
                    }
                }
                Some(index) => {
                    if let Some(app) = self.apps.get_mut(index) {
                        app.touch(touch, &mut self.phone);
                    }
                    if let Some(stop) = self.phone.wanted_stop.take() {
                        self.ask(stop);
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
        self.current = screen;
        self.press = Press::default();
        if let Some(app) = screen.and_then(|index| self.apps.get_mut(index)) {
            app.open();
            log(&format!("ouvre {}", app.name()));
        } else {
            log("accueil");
        }
        self.redraw = true;
    }

    /// Demande confirmation avant un arrêt choisi dans une appli.
    fn ask(&mut self, stop: Stop) {
        let (question, detail, verb) = match stop {
            Stop::PowerOff => ("Éteindre le téléphone ?", CLOSING, TURN_OFF),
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
            vec![None, Some(stop)],
        );
    }

    /// Après un appui long sur Power. Annuler est en bas, le plus près du pouce.
    fn ask_how_to_stop(&mut self) {
        let answers = [
            Answer::new(RESTART).icon(icons::REBOOT),
            Answer::new(TURN_OFF).icon(icons::POWER_OFF),
            Answer::new(CANCEL),
        ];
        let dialog = Dialog::new("Arrêter le téléphone ?", CLOSING, answers);
        self.pose(dialog, vec![Some(Stop::Reboot), Some(Stop::PowerOff), None]);
    }

    fn pose(&mut self, dialog: Dialog, answers: Vec<Option<Stop>>) {
        self.dialog = Some((dialog, answers));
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
            self.redraw = true;
            self.draw();
            self.phone.wake();
            if self.dialog.is_none()
                && let Some(app) = self.shown_app()
            {
                app.wake();
            }
        } else {
            self.phone.sleep();
            if let Some(app) = self.shown_app() {
                app.sleep();
            }
            self.fingers = [None; FINGERS];
        }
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
        let full = std::mem::take(&mut self.redraw);
        if full {
            self.canvas.clear(theme::BACKGROUND);
        }
        if self.dialog.is_none() || full {
            let app = self.current.and_then(|index| self.apps.get_mut(index));
            if let Some(app) = app {
                let height = self.canvas.height();
                self.canvas
                    .clipped(TOP, height, |canvas| app.draw(canvas, &self.phone, full));
            } else {
                self.home
                    .draw(&mut self.canvas, &self.phone, &self.apps, full);
            }
        }
        let header = self.shown_app().map(|app| app.header());
        if header.as_ref().is_some_and(|header| *header != self.header) {
            self.header = header.unwrap_or_default();
            self.top_changed = true;
        }
        if full || self.top_changed {
            self.top_changed = false;
            if self.current.is_some() {
                self.draw_header();
            }
            self.status_bar();
        }
        if let Some((dialog, _)) = &mut self.dialog {
            dialog.draw(&mut self.canvas, full);
        }
        self.show();
    }

    /// Flèche retour, nom et action de l'appli.
    fn draw_header(&mut self) {
        let canvas = &mut self.canvas;
        canvas.fill(Rect::new(0.0, BAR, WIDTH, TOP - BAR), theme::BACKGROUND);
        let pressed = self.press.current();
        let ink = |canvas: &mut Canvas, element: usize, zone: Rect, normal| {
            if pressed == Some(element) {
                canvas.rounded(zone, theme::RADIUS, theme::TEXT);
                theme::BACKGROUND
            } else {
                normal
            }
        };
        let zone = Rect::new(4.0, BAR + 4.0, TOUCH, TOUCH);
        let color = ink(canvas, 0, zone, theme::TEXT);
        icons::draw(canvas, &icons::BACK, at(16.0, BAR + 16.0), 24.0, color);
        let middle = BAR + 28.0;
        let mut room = WIDTH - MARGIN - 52.0;

        self.action = Rect::default();
        if let Some(action) = &self.header.action {
            let width = canvas.measure(text::LABEL, &action.label);
            let icon = action.sign.icon();
            let space = if icon.is_some() { 24.0 } else { 0.0 };
            let left = WIDTH - MARGIN - width - space;
            self.action = Rect::new(left - 12.0, BAR + 4.0, WIDTH - left + 8.0, TOUCH);
            let normal = match action.sign {
                Sign::Trash => theme::DANGER,
                Sign::Pause | Sign::Word => theme::TEXT,
            };
            let color = ink(canvas, 1, self.action, normal);
            if let Some(icon) = icon {
                icons::draw(canvas, &icon, at(left, middle - 10.0), 20.0, color);
            }
            let top = middle - canvas.line(text::LABEL) / 2.0;
            let place = at(left + space, top);
            canvas.text(place, text::LABEL, color, &action.label);
            room = self.action.x - 8.0 - 52.0;
        }
        let style = canvas.fitted(text::TITLE, &self.header.title, room);
        let title = at(52.0, middle - style.line / 2.0);
        canvas.text(title, style, theme::TEXT, &self.header.title);
    }

    /// L'heure à gauche (ou le nom du système sur l'accueil), l'état à droite.
    fn status_bar(&mut self) {
        let canvas = &mut self.canvas;
        let status = &self.phone.status;
        canvas.fill(Rect::new(0.0, 0.0, WIDTH, BAR), theme::BACKGROUND);
        let left = if self.current.is_some() {
            status.clock.time()
        } else {
            "Rustine".to_owned()
        };
        canvas.text(at(MARGIN, 6.0), text::STATUS, theme::TEXT, &left);
        if status.wifi {
            let right = MARGIN + canvas.measure(text::STATUS, &left);
            icons::draw(
                canvas,
                &icons::WIFI,
                at(right + 8.0, 6.0),
                20.0,
                theme::TEXT,
            );
        }

        // L'encoche du Wiko cache le milieu : l'état se résume à droite, sans mot. Les
        // icônes l'accompagnent, et les réglages l'écrivent en toutes lettres.
        let mut right = WIDTH - MARGIN;
        if let Some(battery) = &status.battery {
            let color = phone::battery_state(battery).map_or(theme::TEXT, |(_, color)| color);
            let label = battery.label();
            right -= canvas.measure(text::STATUS, &label);
            canvas.text(at(right, 6.0), text::STATUS, color, &label);
            right -= 24.0;
            icons::draw(canvas, &icons::BATTERY, at(right, 6.0), 20.0, color);
            right -= 28.0;
        } else {
            right -= 20.0;
        }
        // Deux icônes au plus : une batterie faible passe avant l'USB.
        let low = status.battery.as_ref().is_some_and(phone::is_low);
        if low {
            icons::draw(canvas, &icons::ALERT, at(right, 6.0), 20.0, theme::GLUE);
        } else if status.usb {
            icons::draw(canvas, &icons::USB, at(right, 6.0), 20.0, theme::VALVE);
        }
    }

    /// Le symbole seul : le premier écran, et le dernier.
    fn logo(&mut self) {
        // Grille de 64, trois unités par case.
        let (left, top) = ((WIDTH - 192.0) / 2.0, (self.canvas.height() - 192.0) / 2.0);
        let place = |x: f32, y: f32| at(left + 3.0 * x, top + 3.0 * y);
        self.canvas.clear(theme::BACKGROUND);
        let corner = place(12.0, 6.0);
        let body = Rect::new(corner.x, corner.y, 78.0, 156.0);
        self.canvas.rounded(body, 18.0, theme::TEXT);
        self.canvas.disc(place(39.0, 19.0), 51.0, theme::BACKGROUND);
        self.canvas.disc(place(39.0, 19.0), 39.0, theme::PATCH);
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
    use std::{env, path::PathBuf};

    use commun::Reading;

    use super::*;
    use crate::{
        drawing::Drawing,
        preferences::{Colors, Preferences},
        settings::Settings,
        terminal::Terminal,
    };
    use appli::theme::Rgb;

    fn ui() -> Result<Ui, &'static str> {
        let mut phone = Phone::default();
        // Sinon, les couleurs dépendraient de l'heure de l'essai.
        phone.set_preferences(Preferences {
            colors: Colors::Night,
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
        Ui::new(apps, phone)
    }

    /// Pose puis lève un doigt, avec un dessin entre les deux.
    fn tap(ui: &mut Ui, x: f32, y: f32) {
        ui.draw();
        ui.finger(0, Some(at(x, y)));
        ui.draw();
        ui.finger(0, None);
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
        // Quatre tuiles : Dessin en haut à gauche, Réglages en bas à droite.
        tap(&mut ui, 90.0, 600.0);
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
        tap(&mut ui, 90.0, 600.0);
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::PATCH.rgb(false)));
        tap(&mut ui, 270.0, 740.0);
        capture(&mut ui, "dessin-efface");
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::BACKGROUND.rgb(false)));
        Ok(())
    }

    #[test]
    fn settings_change_the_whole_phone() -> Result<(), &'static str> {
        let mut ui = ui()?;
        tap(&mut ui, 265.0, 700.0);
        assert_eq!(ui.current, Some(3));
        capture(&mut ui, "reglages");
        tap(&mut ui, 180.0, 450.0);
        assert!(ui.dialog.is_some(), "installer une version");
        capture(&mut ui, "installer");
        tap(&mut ui, 90.0, 740.0);
        assert!(ui.dialog.is_none());
        tap(&mut ui, 180.0, 385.0);
        assert!(!ui.phone.preferences().vibration);
        tap(&mut ui, 180.0, 320.0);
        capture(&mut ui, "affichage");
        assert_eq!(ui.header.title, "Affichage");
        // « Jour », puis « Très grand ».
        tap(&mut ui, 180.0, 280.0);
        assert_eq!(pixel(&ui, 4.0, 4.0), Some(theme::BACKGROUND.rgb(true)));
        capture(&mut ui, "affichage-jour");
        tap(&mut ui, 180.0, 520.0);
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
}

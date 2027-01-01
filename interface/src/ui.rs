//! Assemble les écrans, et donne à chacun les touchers et les boutons qui le concernent.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use crate::{
    app::{App, BAR, TOP},
    canvas::{Canvas, Point, Rect, WIDTH, at},
    dialog::{Answer, Dialog},
    display::Display,
    home::{Choice, Home},
    icons,
    input::{Button, Event, FINGERS},
    log::log,
    phone::{self, Phone, Stop},
    text,
    theme::{self, MARGIN},
    widgets::{Phase, Press, Touch},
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

/// À qui appartient un doigt, décidé quand il se pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Dialog,
    Back,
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
    dialog: Option<Dialog>,
    back: Press,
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
            back: Press::default(),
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

    /// Lit ce que les programmes des applis ont produit.
    pub fn read_apps(&mut self) {
        let is_running = |ui: &Self| ui.app().is_some_and(App::is_running);
        let before = is_running(self);
        for app in &mut self.apps {
            app.read();
        }
        // « exit » dans le terminal : il n'y a plus rien à montrer.
        if before && !is_running(self) {
            self.show_screen(None);
        }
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
            self.ask(Stop::PowerOff);
        }
    }

    pub fn handle(&mut self, event: Event) {
        if self.stopping {
            return;
        }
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
                } else if self.current.is_some() && BACK.contains(at) {
                    Target::Back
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
                let answer = self.dialog.as_mut().and_then(|dialog| dialog.touch(touch));
                match answer {
                    Some(Answer::Cancel) => {
                        self.dialog = None;
                        self.redraw = true;
                    }
                    Some(Answer::Confirm(stop)) => self.stop(stop),
                    None => {}
                }
            }
            _ if self.dialog.is_some() => {}
            Target::Back => {
                let pressed = self.back.current();
                let chosen = self.back.handle(touch, &[BACK]).is_some();
                self.top_changed |= pressed != self.back.current();
                if chosen {
                    self.show_screen(None);
                }
            }
            Target::Screen(screen) if screen == self.current => match screen {
                None => match self.home.touch(touch) {
                    Some(Choice::Open(app)) => self.show_screen(Some(app)),
                    Some(Choice::Stop(stop)) => self.ask(stop),
                    None => {}
                },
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

    fn app(&self) -> Option<&dyn App> {
        Some(self.apps.get(self.current?)?.as_ref())
    }

    fn show_screen(&mut self, screen: Option<usize>) {
        if let Some(app) = self.current.and_then(|index| self.apps.get_mut(index)) {
            app.close();
        }
        self.current = screen;
        self.back = Press::default();
        if let Some(app) = screen.and_then(|index| self.apps.get_mut(index)) {
            app.open();
            log(&format!("ouvre {}", app.name()));
        } else {
            log("accueil");
        }
        self.redraw = true;
    }

    fn ask(&mut self, stop: Stop) {
        self.dialog = Some(Dialog::new(stop));
        self.redraw = true;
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
        } else {
            self.phone.sleep();
            self.fingers = [None; FINGERS];
        }
    }

    /// Dessine ce qui a changé et l'envoie à l'écran.
    pub fn draw(&mut self) {
        self.open_display();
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
        if full || std::mem::take(&mut self.top_changed) {
            self.header();
            self.status_bar();
        }
        if let Some(dialog) = &mut self.dialog {
            dialog.draw(&mut self.canvas, full);
        }
        self.show();
    }

    /// Flèche retour et nom de l'appli.
    fn header(&mut self) {
        let Some(name) = self.app().map(App::name) else {
            return;
        };
        let canvas = &mut self.canvas;
        canvas.fill(Rect::new(0.0, BAR, WIDTH, TOP - BAR), theme::BACKGROUND);
        let ink = if self.back.current().is_some() {
            let zone = Rect::new(4.0, BAR + 4.0, 48.0, 48.0);
            canvas.rounded(zone, theme::RADIUS, theme::TEXT);
            theme::BACKGROUND
        } else {
            theme::TEXT
        };
        icons::draw(canvas, icons::BACK, at(16.0, BAR + 16.0), 24.0, ink);
        canvas.text(at(52.0, BAR + 12.0), text::TITLE, theme::TEXT, name);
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
        canvas.text(at(MARGIN, 6.0), text::DETAIL, theme::TEXT, &left);

        // L'encoche du Wiko cache le milieu : l'état se résume à droite, sans mot. Les
        // icônes l'accompagnent, et les réglages l'écrivent en toutes lettres.
        let mut right = WIDTH - MARGIN;
        if let Some(battery) = &status.battery {
            let color = phone::battery_state(battery).map_or(theme::TEXT, |(_, color)| color);
            let label = battery.label();
            right -= canvas.measure(text::DETAIL, &label);
            canvas.text(at(right, 6.0), text::DETAIL, color, &label);
            right -= 24.0;
            icons::draw(canvas, icons::BATTERY, at(right, 6.0), 20.0, color);
            right -= 28.0;
        } else {
            right -= 20.0;
        }
        // Deux icônes au plus : une batterie faible passe avant l'USB.
        let low = status.battery.as_ref().is_some_and(phone::is_low);
        if low {
            icons::draw(canvas, icons::ALERT, at(right, 6.0), 20.0, theme::GLUE);
        } else if status.usb {
            icons::draw(canvas, icons::USB, at(right, 6.0), 20.0, theme::VALVE);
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
                self.canvas = canvas;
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
    use crate::{drawing::Drawing, settings::Settings, terminal::Terminal, theme::Rgb};

    fn ui() -> Result<Ui, &'static str> {
        let mut phone = Phone::default();
        phone.status.usb = true;
        phone.status.battery = Some(Reading {
            percent: 100,
            estimated: true,
            charging: true,
            microvolts: None,
        });
        phone.status.clock = crate::clock::Clock::at(1_798_816_200);
        let mut terminal = Terminal::shell();
        terminal.feed("/ # uname -m\r\narmv7l\r\n/ # ls\r\n\x1b[1;34mbin\x1b[m  init  \x1b[1;34mdata\x1b[m  \x1b[1;32mhello\x1b[m\r\n/ # echo \"d\u{e9}j\u{e0} 100 % {ok} ~ 0Oo1lI\"\r\n\x1b[7m inverse \x1b[m\r\n/ # ");
        let apps: Vec<Box<dyn App>> = vec![
            Box::new(Drawing::default()),
            Box::new(terminal),
            Box::new(Terminal::journal()),
            Box::new(Settings::default()),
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
        assert!(hidden.all(|x| pixel(&ui, x, 16.0) == Some(theme::BACKGROUND)));
        // Quatre tuiles : Dessin en haut à gauche, Réglages en bas à droite.
        tap(&mut ui, 90.0, 500.0);
        assert_eq!(ui.current, Some(0));
        capture(&mut ui, "dessin-vide");
        ui.finger(0, Some(at(60.0, 200.0)));
        ui.finger(1, Some(at(60.0, 400.0)));
        ui.finger(0, Some(at(300.0, 200.0)));
        ui.finger(1, Some(at(300.0, 820.0)));
        ui.finger(0, None);
        ui.finger(1, None);
        capture(&mut ui, "dessin");
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::PATCH));
        assert_eq!(pixel(&ui, 120.0, 505.0), Some(theme::VALVE));
        assert_eq!(pixel(&ui, 292.0, 790.0 - 20.0), Some(theme::BACKGROUND));
        // Le dessin revient après l'accueil, mais pas après « Effacer ».
        tap(&mut ui, 24.0, 60.0);
        assert_eq!(ui.current, None);
        tap(&mut ui, 90.0, 500.0);
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::PATCH));
        tap(&mut ui, 180.0, 740.0);
        assert_eq!(pixel(&ui, 180.0, 200.0), Some(theme::BACKGROUND));
        tap(&mut ui, 24.0, 60.0);
        tap(&mut ui, 265.0, 600.0);
        assert_eq!(ui.current, Some(3));
        capture(&mut ui, "reglages");
        tap(&mut ui, 180.0, 610.0);
        assert!(ui.dialog.is_some());
        capture(&mut ui, "fastboot");
        Ok(())
    }

    #[test]
    fn a_finger_kept_on_a_closed_screen_does_nothing() -> Result<(), &'static str> {
        let mut ui = ui()?;
        ui.draw();
        ui.finger(1, Some(at(270.0, 740.0)));
        ui.ask(Stop::PowerOff);
        ui.draw();
        ui.finger(1, None);
        assert!(ui.dialog.is_some() && !ui.stopping);
        capture(&mut ui, "eteindre");
        // « Annuler ».
        tap(&mut ui, 90.0, 740.0);
        assert!(ui.dialog.is_none());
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
}

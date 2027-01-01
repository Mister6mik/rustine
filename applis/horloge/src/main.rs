//! Horloge : l'heure, un minuteur et un chronomètre.

mod stopwatch;
mod timer;

use std::{
    f32::consts::TAU,
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::Clock,
    icons::{self, Icon},
    program::{Event, Header, Program, System},
    text, theme,
    widgets::{self, Kind, Phase, Press, TABS, TOUCH, Touch},
};
use stopwatch::Stopwatch;
use timer::{MAX_MINUTES, State, Timer};

const NAMES: [&str; 3] = ["Heure", "Minuteur", "Chrono"];
/// Côté du cadran.
const DIAL: f32 = 328.0;
/// Hauteur d'une rangée de boutons, marges comprises.
const FOOT: f32 = TOUCH + 32.0;
/// Un bouton tenu répète après ce délai, puis à ce rythme.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(80);
/// Le téléphone vibre à ce rythme quand le minuteur est terminé, pendant une minute.
const RING_EVERY: Duration = Duration::from_secs(1);
const RINGS: u32 = 60;
/// Tours affichés : les derniers.
const LAPS: usize = 7;

fn main() -> ExitCode {
    appli::run(App::default())
}

/// Ce qu'un bouton fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Less,
    More,
    Start,
    Cancel,
    Pause,
    Resume,
    StopRinging,
    StartWatch,
    StopWatch,
    Lap,
    Reset,
}

/// Ce que montre le cadran.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Dial {
    /// Point en pastille, et vrai si tous les autres sont allumés.
    position: usize,
    filled: bool,
    figures: String,
    caption: String,
}

/// Tout ce qui est affiché. On ne redessine que ce qui change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Shown {
    tab: usize,
    /// Le minuteur est terminé : tout l'écran le dit.
    ringing: bool,
    dial: Option<Dial>,
    /// Mention sous le cadran.
    note: &'static str,
    /// Chiffres du chronomètre, et ses tours.
    watch: Option<String>,
    laps: Vec<Duration>,
    buttons: Vec<Action>,
    pressed: Option<usize>,
}

#[derive(Default)]
struct App {
    tab: usize,
    visible: bool,
    timer: Timer,
    watch: Stopwatch,
    press: Press,
    tab_press: Press,
    places: Vec<Rect>,
    tabs: Vec<Rect>,
    /// Bouton tenu qui répète, et prochaine répétition.
    repeat: Option<(Action, Instant)>,
    /// Prochaine vibration, et nombre restant.
    ring: Option<(Instant, u32)>,
    shown: Shown,
}

impl App {
    fn buttons(&self) -> Vec<Action> {
        match (self.tab, self.timer.state()) {
            (_, State::Done) => vec![Action::StopRinging],
            (1, State::Idle) => vec![Action::Less, Action::More, Action::Start],
            (1, State::Running) => vec![Action::Cancel, Action::Pause],
            (1, State::Paused) => vec![Action::Cancel, Action::Resume],
            (2, _) if self.watch.is_running() => vec![Action::Lap, Action::StopWatch],
            (2, _) if self.watch.elapsed().is_zero() => vec![Action::StartWatch],
            (2, _) => vec![Action::Reset, Action::StartWatch],
            _ => Vec::new(),
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Less => self.timer.adjust(false),
            Action::More => self.timer.adjust(true),
            Action::Start => self.timer.start(),
            Action::Cancel => self.timer.cancel(),
            Action::Pause => self.timer.pause(),
            Action::Resume => self.timer.resume(),
            Action::StopRinging => {
                self.timer.cancel();
                self.ring = None;
                self.tab = 1;
            }
            Action::StartWatch => self.watch.start(),
            Action::StopWatch => self.watch.stop(),
            Action::Lap => self.watch.lap(),
            Action::Reset => self.watch = Stopwatch::default(),
        }
    }

    fn wanted(&self) -> Shown {
        let mut shown = Shown {
            tab: self.tab,
            ringing: self.timer.state() == State::Done,
            buttons: self.buttons(),
            pressed: self.press.current(),
            ..Shown::default()
        };
        match self.tab {
            _ if shown.ringing => {}
            0 => {
                let clock = Clock::now();
                shown.note = if clock.is_summer() {
                    "Paris, heure d'été"
                } else {
                    "Paris, heure d'hiver"
                };
                shown.dial = Some(Dial {
                    position: clock.minute(),
                    filled: false,
                    figures: clock.time(),
                    caption: clock.date(),
                });
            }
            1 => {
                let idle = self.timer.state() == State::Idle;
                let minutes = self.timer.minutes();
                let unit = if minutes > 1 { "minutes" } else { "minute" };
                shown.dial = Some(Dial {
                    position: if idle { 0 } else { self.timer.position() },
                    filled: idle,
                    figures: self.timer.figures(),
                    caption: if idle {
                        unit.to_owned()
                    } else {
                        format!("sur {minutes} {unit}")
                    },
                });
            }
            _ => {
                shown.watch = Some(stopwatch::figures(self.watch.elapsed()));
                shown.laps = self.watch.laps().to_vec();
            }
        }
        shown
    }
}

impl Program for App {
    fn header(&self) -> Header {
        Header::new("Horloge")
    }

    fn touch(&mut self, touch: Touch, _system: &mut System) {
        let buttons = self.buttons();
        let action = |index: usize| buttons.get(index).copied();
        let chosen = self.press.handle(touch, &self.places).and_then(action);
        let held = self.press.current().and_then(action);
        let repeats = |action: &Action| matches!(action, Action::Less | Action::More);
        match touch.phase {
            // Ces deux boutons agissent dès l'appui, puis se répètent.
            Phase::Down => {
                if let Some(action) = held.filter(repeats) {
                    self.act(action);
                    self.repeat = Some((action, Instant::now() + REPEAT_AFTER));
                }
            }
            Phase::Move | Phase::Up if held.is_none() => self.repeat = None,
            _ => {}
        }
        if let Some(action) = chosen.filter(|action| !repeats(action)) {
            self.act(action);
        }
        if self.timer.state() != State::Done
            && let Some(tab) = self.tab_press.handle(touch, &self.tabs)
        {
            self.tab = tab;
        }
    }

    fn event(&mut self, event: Event, _system: &mut System) {
        match event {
            Event::Show => self.visible = true,
            Event::Hide => {
                self.visible = false;
                self.press = Press::default();
                self.tab_press = Press::default();
                self.repeat = None;
            }
            Event::Back | Event::Action => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let shown = if !self.visible {
            None
        } else if self.tab == 2 {
            self.watch.next_change()
        } else if self.tab == 1 {
            self.timer.next_change()
        } else {
            Some(Instant::now() + Clock::until_next_minute())
        };
        let repeat = self.repeat.map(|(_, when)| when);
        let ring = self.ring.map(|(when, _)| when);
        [shown, repeat, ring, self.timer.end()]
            .into_iter()
            .flatten()
            .min()
    }

    fn tick(&mut self, system: &mut System) {
        let now = Instant::now();
        if let Some((action, when)) = self.repeat
            && when <= now
        {
            self.act(action);
            self.repeat = Some((action, now + REPEAT_EVERY));
        }
        if self.timer.finish() {
            self.press = Press::default();
            self.ring = Some((now, RINGS));
            system.come_forward();
        }
        if let Some((when, left)) = self.ring
            && when <= now
        {
            system.vibrate(500);
            self.ring = (left > 1).then(|| (now + RING_EVERY, left - 1));
        }
    }

    fn is_busy(&self) -> bool {
        self.timer.state() != State::Idle || self.watch.is_running()
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let wanted = self.wanted();
        if !full && wanted == self.shown {
            return;
        }
        let old = std::mem::replace(&mut self.shown, wanted);
        let new = &self.shown;
        let height = canvas.height();
        let everything = full
            || old.tab != new.tab
            || old.ringing != new.ringing
            || old.buttons.len() != new.buttons.len();
        let paper = if new.ringing {
            theme::PATCH
        } else {
            theme::BACKGROUND
        };
        if everything {
            canvas.clear(paper);
        }
        let foot = height - if new.ringing { 0.0 } else { TABS };
        self.places = places(&new.buttons, foot);
        if everything || old.buttons != new.buttons || old.pressed != new.pressed {
            for (index, (place, action)) in self.places.iter().zip(&new.buttons).enumerate() {
                let (label, icon, kind) = look(*action);
                let pressed = new.pressed == Some(index) || new.ringing;
                // Les coins du bouton précédent ne doivent pas rester.
                canvas.fill(*place, paper);
                widgets::button(canvas, *place, kind, icon, label, pressed);
            }
        }
        if new.ringing {
            if everything {
                draw_end(canvas, foot);
            }
            return;
        }
        if everything {
            self.tabs = widgets::tab_places(3, height);
            widgets::tabs(canvas, &self.tabs, &NAMES, new.tab);
        }
        let top = self.places.first().map_or(foot, |place| place.y - 16.0);
        if let Some(dial) = &new.dial {
            let note = if new.note.is_empty() { 0.0 } else { 48.0 };
            let corner = (top - DIAL - note) / 2.0;
            draw_dial(
                canvas,
                corner,
                dial,
                old.dial.as_ref().filter(|_| !everything),
            );
            if everything || old.note != new.note {
                let place = Rect::new(0.0, corner + DIAL + 24.0, WIDTH, 24.0);
                canvas.fill(place, theme::BACKGROUND);
                canvas.centered(place, text::BODY, theme::TEXT_SOFT, new.note);
            }
        }
        if let Some(figures) = &new.watch {
            if everything || old.watch != new.watch {
                canvas.fill(Rect::new(0.0, 40.0, WIDTH, 92.0), theme::BACKGROUND);
                canvas.figures(at(16.0, 48.0), text::HOUR, theme::TEXT, figures);
            }
            if everything || old.laps != new.laps {
                draw_laps(canvas, &new.laps);
            }
        }
    }
}

/// Places des boutons : le dernier d'un nombre impair occupe toute la largeur.
fn places(buttons: &[Action], bottom: f32) -> Vec<Rect> {
    let last = bottom - FOOT + 16.0;
    let wide = Rect::new(16.0, last, WIDTH - 32.0, TOUCH);
    match buttons.len() {
        0 => Vec::new(),
        1 => vec![wide],
        2 => widgets::pair(last).to_vec(),
        _ => {
            let mut places = widgets::pair(last - 64.0).to_vec();
            places.push(wide);
            places
        }
    }
}

fn look(action: Action) -> (&'static str, Option<Icon>, Kind) {
    match action {
        Action::Less => ("1 min de moins", None, Kind::Secondary),
        Action::More => ("1 min de plus", None, Kind::Secondary),
        Action::Start | Action::StartWatch => ("Démarrer", Some(icons::PLAY), Kind::Main),
        Action::Cancel => ("Annuler", None, Kind::Secondary),
        Action::Pause => ("Pause", Some(icons::PAUSE), Kind::Main),
        Action::Resume => ("Reprendre", Some(icons::PLAY), Kind::Main),
        Action::StopRinging | Action::StopWatch => ("Arrêter", None, Kind::Main),
        Action::Lap => ("Tour", None, Kind::Secondary),
        Action::Reset => ("Remettre à zéro", None, Kind::Secondary),
    }
}

/// Les soixante points du cadran, dans le sens des aiguilles.
fn points(center: Point) -> impl Iterator<Item = (usize, Point)> {
    (0..60_u8).map(move |index| {
        let angle = TAU * f32::from(index) / 60.0;
        let place = at(
            center.x + 148.0 * angle.sin(),
            center.y - 148.0 * angle.cos(),
        );
        (index.into(), place)
    })
}

/// Dessine le cadran, en ne touchant qu'aux points et au texte qui changent.
fn draw_dial(canvas: &mut Canvas, top: f32, dial: &Dial, old: Option<&Dial>) {
    let center = at(WIDTH / 2.0, top + DIAL / 2.0);
    if old.is_none_or(|old| (old.position, old.filled) != (dial.position, dial.filled)) {
        // Les points sont proches : tous sont effacés avant d'être redessinés.
        for (_, place) in points(center) {
            canvas.disc(place, 14.0, theme::BACKGROUND);
        }
        for (index, place) in points(center) {
            let (radius, color) = if index == dial.position {
                (12.0, theme::PATCH)
            } else {
                let radius = if index.is_multiple_of(5) { 5.0 } else { 3.0 };
                let on = dial.filled || index < dial.position;
                (radius, if on { theme::TEXT } else { theme::OUTLINE })
            };
            canvas.disc(place, radius, color);
        }
    }
    if old.is_none_or(|old| old.figures != dial.figures || old.caption != dial.caption) {
        let band = Rect::new(center.x - 126.0, center.y - 52.0, 252.0, 104.0);
        canvas.fill(band, theme::BACKGROUND);
        let width = canvas.measure_figures(text::HOUR, &dial.figures);
        let place = at(center.x - width / 2.0, center.y - 52.0);
        canvas.figures(place, text::HOUR, theme::TEXT, &dial.figures);
        let caption = Rect::new(band.x, center.y + 28.0, band.w, 24.0);
        canvas.centered(caption, text::LABEL, theme::TEXT_SOFT, &dial.caption);
    }
}

/// Le minuteur est terminé.
fn draw_end(canvas: &mut Canvas, bottom: f32) {
    let middle = (bottom - FOOT) / 2.0;
    canvas.figures(
        at(16.0, middle - 60.0),
        text::HOUR,
        theme::ON_PATCH,
        "00:00",
    );
    let label = at(16.0, middle + 28.0);
    canvas.text(label, text::TITLE, theme::ON_PATCH, "Minuteur terminé");
}

fn draw_laps(canvas: &mut Canvas, laps: &[Duration]) {
    canvas.fill(Rect::new(0.0, 168.0, WIDTH, 48.0 * 7.0), theme::BACKGROUND);
    let mut y = 168.0;
    for (index, lap) in laps.iter().enumerate().rev().take(LAPS) {
        if y > 168.0 {
            canvas.fill(Rect::new(16.0, y, WIDTH - 32.0, 1.0), theme::LINE);
        }
        let name = format!("Tour {}", index + 1);
        canvas.text(at(16.0, y + 12.0), text::LABEL, theme::TEXT, &name);
        let time = stopwatch::figures(*lap);
        let width = canvas.measure_figures(text::BODY, &time);
        let place = at(WIDTH - 16.0 - width, y + 12.0);
        canvas.figures(place, text::BODY, theme::TEXT, &time);
        y += 48.0;
    }
}

/// Le réglage ne dépasse pas le cadran.
const _: () = assert!(MAX_MINUTES <= 60);

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, path::PathBuf};

    fn capture(app: &mut App, canvas: &mut Canvas, name: &str) {
        app.draw(canvas, false);
        if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
            let path = PathBuf::from(folder).join(format!("horloge-{name}.ppm"));
            assert!(canvas.save(&path).is_ok());
        }
    }

    /// Touche le bouton qui fait `action`.
    fn press(app: &mut App, canvas: &mut Canvas, action: Action) {
        app.draw(canvas, false);
        let index = app.buttons().iter().position(|a| *a == action);
        let place = index.and_then(|index| app.places.get(index).copied());
        assert!(place.is_some(), "{action:?} absent");
        tap(app, place.unwrap_or_default());
    }

    fn tap(app: &mut App, place: Rect) {
        for phase in [Phase::Down, Phase::Up] {
            let touch = Touch {
                finger: 0,
                phase,
                at: place.center(),
            };
            app.touch(touch, &mut System::default());
        }
    }

    #[test]
    fn every_screen_can_be_reached_and_drawn() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1384)?;
        canvas.clear(theme::BACKGROUND);
        let mut app = App::default();
        app.event(Event::Show, &mut System::default());
        app.draw(&mut canvas, true);
        capture(&mut app, &mut canvas, "heure");
        let tab = |app: &mut App, index: usize| {
            let place = app.tabs.get(index).copied().unwrap_or_default();
            tap(app, place);
        };
        tab(&mut app, 1);
        press(&mut app, &mut canvas, Action::More);
        capture(&mut app, &mut canvas, "reglage");
        assert_eq!(app.timer.minutes(), 11);
        assert!(!app.is_busy());
        press(&mut app, &mut canvas, Action::Start);
        assert!(app.is_busy());
        app.timer.skip(Duration::from_secs(7 * 60 + 23));
        capture(&mut app, &mut canvas, "minuteur");
        press(&mut app, &mut canvas, Action::Pause);
        press(&mut app, &mut canvas, Action::Resume);
        app.timer.skip(Duration::from_mins(4));
        app.tick(&mut System::default());
        assert!(app.ring.is_some());
        capture(&mut app, &mut canvas, "termine");
        press(&mut app, &mut canvas, Action::StopRinging);
        assert!(!app.is_busy());
        app.draw(&mut canvas, false);
        tab(&mut app, 2);
        press(&mut app, &mut canvas, Action::StartWatch);
        for seconds in [15, 14, 12] {
            app.watch.skip(Duration::from_millis(seconds * 1000 + 130));
            press(&mut app, &mut canvas, Action::Lap);
        }
        capture(&mut app, &mut canvas, "chrono");
        press(&mut app, &mut canvas, Action::StopWatch);
        press(&mut app, &mut canvas, Action::Reset);
        assert!(app.watch.elapsed().is_zero());
        Ok(())
    }

    #[test]
    fn partial_drawing_matches_a_full_one() -> Result<(), &'static str> {
        let (mut canvas, mut fresh) = (Canvas::new(720, 1384)?, Canvas::new(720, 1384)?);
        let mut app = App {
            tab: 1,
            ..App::default()
        };
        app.timer.start();
        app.draw(&mut canvas, true);
        for _ in 0..25 {
            app.timer.skip(Duration::from_secs(13));
            app.draw(&mut canvas, false);
        }
        // À l'arrêt, le second dessin montre la même seconde.
        app.timer.pause();
        app.draw(&mut canvas, false);
        app.draw(&mut fresh, true);
        let mut point = at(0.5, 0.5);
        while point.y < canvas.height() {
            let (x, y) = (point.x, point.y);
            assert_eq!(canvas.pixel(x, y), fresh.pixel(x, y), "{point:?}");
            point.x += 1.0;
            if point.x > WIDTH {
                point = at(0.5, y + 1.0);
            }
        }
        Ok(())
    }
}

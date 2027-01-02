//! Régler un réveil : l'heure sur le cadran, puis les jours.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    program::System,
    text::{self, Style},
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

use crate::{
    list::Entry,
    ring::{self, RADIUS},
};

const CENTER: Point = at(WIDTH / 2.0, 148.0);
const TIME: Style = text::HOUR.exactly(0.68);
/// Le doigt peut se poser à cette distance du cercle, de chaque côté.
const REACH: f32 = 40.0;
/// Les chiffres du milieu, qui choisissent entre l'heure et les minutes.
const MIDDLE: f32 = 80.0;
/// Jours, du lundi au dimanche.
const LETTERS: [&str; 7] = ["L", "M", "M", "J", "V", "S", "D"];
const DAYS_TOP: f32 = 332.0;
const DAYS_HEIGHT: f32 = 60.0;
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Vibration à chaque repère franchi.
const NOTCH: u16 = 20;

/// Ce que fait le bouton du bas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Garder ce nouveau réveil.
    Add,
    /// Supprimer celui-là.
    Remove,
    /// Un réglage a changé.
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    entry: Entry,
    words: String,
    minutes: bool,
    pressed: Option<usize>,
}

/// L'écran de réglage.
#[derive(Debug)]
pub struct Editor {
    pub entry: Entry,
    /// Place dans la liste. Un nouveau n'y est pas encore.
    pub index: Option<usize>,
    /// Le cadran règle les minutes, et non l'heure.
    minutes: bool,
    sliding: Option<usize>,
    press: Press,
    shown: Option<Shown>,
}

/// Éléments à presser : les sept jours, l'heure, les minutes, puis le bouton.
fn places(height: f32) -> [Rect; 10] {
    let width = ROOM / 7.0;
    let half = |x| Rect::new(x, CENTER.y - 36.0, MIDDLE, 72.0);
    let mut places = [Rect::new(MARGIN, DAYS_TOP, width, DAYS_HEIGHT); 10];
    let mut x = MARGIN;
    for place in &mut places {
        place.x = x;
        x += width;
    }
    let [.., hour, minute, button] = &mut places;
    *hour = half(CENTER.x - MIDDLE);
    *minute = half(CENTER.x);
    *button = Rect::new(MARGIN, height - MARGIN - TOUCH, ROOM, TOUCH);
    places
}

impl Editor {
    pub fn new(entry: Entry, index: Option<usize>) -> Self {
        Self {
            entry,
            index,
            minutes: false,
            sliding: None,
            press: Press::default(),
            shown: None,
        }
    }

    pub fn release(&mut self) {
        self.press = Press::default();
        self.sliding = None;
    }

    /// Fait tourner la pastille. Renvoie vrai si l'heure a changé.
    fn turn(&mut self, finger: Point, system: &mut System) -> bool {
        let before = self.entry.alarm.minute;
        let (hour, minute) = (before / 60, before % 60);
        let (after, notch) = if self.minutes {
            let minute = ring::pointed(CENTER, finger, 60);
            (hour * 60 + minute, minute.is_multiple_of(5))
        } else {
            (ring::pointed(CENTER, finger, 24) * 60 + minute, true)
        };
        if after != before && notch {
            system.vibrate(NOTCH);
        }
        self.entry.alarm.minute = after;
        after != before
    }

    pub fn touch(&mut self, touch: Touch, height: f32, system: &mut System) -> Option<Choice> {
        let (dx, dy) = (touch.at.x - CENTER.x, touch.at.y - CENTER.y);
        let distance = dx.hypot(dy);
        match (touch.phase, self.sliding) {
            (Phase::Down, None) if (distance - RADIUS).abs() <= REACH && touch.at.y < 300.0 => {
                self.sliding = Some(touch.finger);
                return self.turn(touch.at, system).then_some(Choice::Changed);
            }
            (Phase::Move, Some(finger)) if finger == touch.finger => {
                // Près du centre, le moindre tremblement ferait le tour du cadran.
                let far = distance > RADIUS / 3.0;
                return (far && self.turn(touch.at, system)).then_some(Choice::Changed);
            }
            (Phase::Up, Some(finger)) if finger == touch.finger => {
                // L'heure est choisie : les minutes suivent.
                self.sliding = None;
                self.minutes = true;
                return None;
            }
            _ => {}
        }
        match self.press.handle(touch, &places(height))? {
            day @ 0..7 => {
                self.entry.alarm.days ^= 1 << day;
                return Some(Choice::Changed);
            }
            7 => self.minutes = false,
            8 => self.minutes = true,
            _ if self.index.is_some() => return Some(Choice::Remove),
            _ => return Some(Choice::Add),
        }
        None
    }

    pub fn draw(&mut self, canvas: &mut Canvas, now: i64, full: bool) {
        let mut armed = self.entry;
        if armed.on {
            armed.arm(now);
        }
        let wanted = Shown {
            entry: self.entry,
            words: armed.words(now),
            minutes: self.minutes,
            pressed: self.press.current(),
        };
        if !full && self.shown.as_ref() == Some(&wanted) {
            return;
        }
        canvas.clear(theme::BACKGROUND);
        self.dial(canvas);

        let style = canvas.fitted(text::LABEL, &wanted.words, ROOM);
        let line = Rect::new(MARGIN, 292.0, ROOM, 32.0);
        canvas.centered(line, style, theme::TEXT, &wanted.words);

        let places = places(canvas.height());
        for (index, (place, letter)) in places.iter().zip(LETTERS).enumerate() {
            let pressed = wanted.pressed == Some(index);
            let on = self.entry.alarm.days >> index & 1 == 1;
            let ink = match (pressed, on) {
                (true, _) => {
                    canvas.rounded(place.inset(2.0), theme::RADIUS, theme::TEXT);
                    theme::BACKGROUND
                }
                (_, true) => theme::TEXT,
                _ => theme::TEXT_SOFT,
            };
            let style = canvas.fitted(text::LABEL, letter, place.w - 12.0);
            let top = Rect::new(place.x, place.y + 4.0, place.w, 36.0);
            canvas.centered(top, style, ink, letter);
            let dot = at(place.center().x, place.y + 47.0);
            if on {
                canvas.disc(dot, 6.0, theme::PATCH);
            } else {
                canvas.disc(dot, 3.0, theme::OUTLINE);
            }
        }

        let [.., button] = places;
        let words = "Il sonne même si les sons sont coupés. Le téléphone doit rester allumé.";
        let style = canvas.sized(text::BODY);
        let mut y = DAYS_TOP + DAYS_HEIGHT + 28.0;
        for line in canvas.wrap(text::BODY, words, ROOM) {
            if y + style.line <= button.y {
                canvas.text(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, &line);
            }
            y += style.line;
        }
        let (label, kind) = if self.index.is_some() {
            ("Supprimer", Kind::Danger)
        } else {
            ("Ajouter", Kind::Main)
        };
        widgets::button(canvas, button, kind, None, label, wanted.pressed == Some(9));
        self.shown = Some(wanted);
    }

    fn dial(&self, canvas: &mut Canvas) {
        let (hour, minute) = (self.entry.alarm.minute / 60, self.entry.alarm.minute % 60);
        let (count, big, position) = if self.minutes {
            (60, 5, minute)
        } else {
            (24, 6, hour)
        };
        ring::draw(canvas, CENTER, count, big, Some(position));
        let quarter = count / 4;
        for index in 0..4 {
            let place = ring::place(CENTER, RADIUS - 24.0, index, 4);
            let label = (index * quarter).to_string();
            let style = text::DETAIL.exactly(1.0);
            let band = Rect::new(place.x - 16.0, place.y - 12.0, 32.0, 24.0);
            canvas.centered(band, style, theme::TEXT_SOFT, &label);
        }
        let colors = if self.minutes {
            (theme::TEXT_SOFT, theme::TEXT)
        } else {
            (theme::TEXT, theme::TEXT_SOFT)
        };
        let top = CENTER.y - TIME.line / 2.0;
        let colon = canvas.measure(TIME, ":");
        let text = format!("{hour:02}");
        let width = canvas.measure_figures(TIME, &text);
        let left = at(CENTER.x - colon / 2.0 - width - 2.0, top);
        canvas.figures(left, TIME, colors.0, &text);
        let middle = at(CENTER.x - colon / 2.0, top);
        canvas.text(middle, TIME, theme::TEXT_SOFT, ":");
        let right = at(CENTER.x + colon / 2.0 + 2.0, top);
        canvas.figures(right, TIME, colors.1, &format!("{minute:02}"));
    }
}

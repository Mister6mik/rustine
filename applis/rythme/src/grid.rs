//! La grille : huit cases par son, la vitesse et les motifs.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons, text,
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

use crate::{
    beat::{Book, MOST, Pattern, SPEED, STEPS},
    sound::VOICES,
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Une case, et l'espace entre deux.
const CELL: f32 = 36.0;
const GAP: f32 = (ROOM - 8.0 * CELL) / 7.0;

const DARK: Color = Color::Exact([0x14, 0x17, 0x1a]);

/// Nom, papier et encre de chaque son. Le charley suit le thème, pour se voir de jour.
pub const VOICE: [(&str, Color, Color); VOICES] = [
    ("Caisse", Color::Exact([0xff, 0xd2, 0x3f]), DARK),
    ("Claire", Color::Exact([0x5c, 0xc8, 0xde]), DARK),
    ("Charley", theme::TEXT, theme::BACKGROUND),
    ("Clap", Color::Exact([0xff, 0xa3, 0xb1]), DARK),
];

/// Ce que l'utilisateur a choisi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Set { voice: usize, step: usize, on: bool },
    Speed(u8),
    Pattern(usize),
    Clear,
    Toggle,
}

/// Ce que fait un doigt posé sur la grille.
#[derive(Clone, Copy, Debug)]
enum Hold {
    /// Il pose ou enlève. La dernière case touchée.
    Cells(bool, (usize, usize)),
    Slider,
}

#[derive(Default)]
pub struct Grid {
    fingers: Vec<(usize, Hold)>,
    press: Press,
    /// Haut des cases de chaque son, et leur hauteur.
    rows: [f32; VOICES],
    high: f32,
    track: Rect,
    /// Deux boutons, puis les motifs.
    places: Vec<Rect>,
}

/// Le centre de cette case, dans la largeur.
pub fn middle(step: usize) -> f32 {
    (0..step).fold(MARGIN + CELL / 2.0, |x, _| x + CELL + GAP)
}

impl Grid {
    pub fn pressed(&self) -> Option<usize> {
        self.press.current()
    }

    pub fn release(&mut self) {
        self.fingers.clear();
        self.press = Press::default();
    }

    /// Toute la case répond, et l'espace autour aussi.
    fn cell_at(&self, point: Point) -> Option<(usize, usize)> {
        let near = |top: f32| (top - 4.0..top + self.high + 4.0).contains(&point.y);
        let voice = self.rows.iter().position(|top| near(*top))?;
        let half = f32::midpoint(CELL, GAP);
        let step = (0..STEPS).position(|step| (middle(step) - point.x).abs() <= half)?;
        Some((voice, step))
    }

    fn speed_at(&self, x: f32) -> Choice {
        let (slow, fast) = SPEED;
        let share = widgets::slider_value(self.track, x);
        let speed = f32::from(slow) + f32::from(fast - slow) * share;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "de 60 à 180"
        )]
        let speed = speed.round() as u8;
        // De deux en deux, le doigt tombe juste.
        Choice::Speed(speed - speed % 2)
    }

    pub fn touch(&mut self, touch: Touch, pattern: &Pattern) -> Option<Choice> {
        if let Some(place) = self.press.handle(touch, &self.places) {
            return Some(match place {
                0 => Choice::Clear,
                1 => Choice::Toggle,
                place => Choice::Pattern(place - 2),
            });
        }
        let known = self.fingers.iter().position(|(f, _)| *f == touch.finger);
        match (touch.phase, known) {
            (Phase::Down, None) => {
                if let Some((voice, step)) = self.cell_at(touch.at) {
                    let on = !pattern.has(voice, step);
                    let hold = Hold::Cells(on, (voice, step));
                    self.fingers.push((touch.finger, hold));
                    return Some(Choice::Set { voice, step, on });
                }
                let slider = Rect {
                    y: self.track.center().y - TOUCH / 2.0,
                    h: TOUCH,
                    ..self.track
                };
                if slider.contains(touch.at) {
                    self.fingers.push((touch.finger, Hold::Slider));
                    return Some(self.speed_at(touch.at.x));
                }
                None
            }
            (Phase::Move, Some(index)) => {
                let cell = self.cell_at(touch.at);
                let (_, hold) = self.fingers.get_mut(index)?;
                match hold {
                    Hold::Slider => Some(self.speed_at(touch.at.x)),
                    Hold::Cells(on, last) => {
                        let (voice, step) = cell.filter(|cell| cell != last)?;
                        *last = (voice, step);
                        let on = *on;
                        (pattern.has(voice, step) != on).then_some(Choice::Set { voice, step, on })
                    }
                }
            }
            (Phase::Up, Some(index)) => {
                self.fingers.remove(index);
                None
            }
            _ => None,
        }
    }

    /// `kept` : le motif vidé peut revenir. `playing` : `None` si cette version de Rustine ne
    /// sait pas jouer.
    pub fn draw(&mut self, canvas: &mut Canvas, book: &Book, kept: bool, playing: Option<bool>) {
        canvas.clear(theme::BACKGROUND);
        let pattern = book.current();
        let pressed = self.press.current();
        let bottom = canvas.height() - MARGIN - TOUCH;
        let buttons = widgets::pair(bottom);
        let [left, right] = buttons;
        let (kind, label) = match (kept, pattern.is_empty()) {
            (true, _) => (Kind::Secondary, "Rétablir"),
            (false, true) => (Kind::Disabled, "Vider"),
            (false, false) => (Kind::Secondary, "Vider"),
        };
        widgets::button(canvas, left, kind, None, label, pressed == Some(0));
        draw_toggle(canvas, right, playing, pressed == Some(1));

        let top = bottom - 12.0 - TOUCH;
        self.places = buttons.to_vec();
        self.places.extend((0..MOST).map(|index| {
            let x = middle(index) - CELL / 2.0;
            Rect::new(x, top, CELL, TOUCH)
        }));
        let all = book.patterns.iter().zip(self.places.iter().skip(2));
        for (index, (pattern, place)) in all.enumerate() {
            let held = pressed == Some(index + 2);
            draw_number(canvas, *place, index, pattern, index == book.chosen || held);
        }
        let top = self.draw_speed(canvas, pattern.speed, top - 8.0);
        self.draw_cells(canvas, &pattern, top - 12.0);
    }

    /// Écrit la vitesse au-dessus de ce bas. Renvoie son haut.
    fn draw_speed(&mut self, canvas: &mut Canvas, speed: u8, bottom: f32) -> f32 {
        self.track = Rect::new(MARGIN, bottom - 24.0, ROOM, 8.0);
        let top = self.track.y - 12.0 - canvas.line(text::BODY);
        let words = format!("{speed} temps par minute");
        let room = ROOM - canvas.measure(text::BODY_STRONG, "Vitesse") - 12.0;
        canvas.text(at(MARGIN, top), text::BODY_STRONG, theme::TEXT, "Vitesse");
        let style = canvas.fitted(text::BODY, &words, room);
        let x = WIDTH - MARGIN - canvas.measure(style, &words);
        canvas.text(at(x, top), style, theme::TEXT_SOFT, &words);
        let (slow, fast) = SPEED;
        let share = u32::from(speed.saturating_sub(slow)) * 100 / u32::from(fast - slow);
        widgets::slider(canvas, self.track, u8::try_from(share).unwrap_or(100));
        top
    }

    fn draw_cells(&mut self, canvas: &mut Canvas, pattern: &Pattern, bottom: f32) {
        let top = 40.0;
        let label = canvas.sized(text::DETAIL);
        let row = (bottom - top) / 4.0;
        self.high = (row - label.line - 16.0).clamp(CELL, 64.0);
        let mut y = top;
        for (voice, ((name, paper, _), place)) in VOICE.iter().zip(&mut self.rows).enumerate() {
            canvas.text(at(MARGIN, y), label, theme::TEXT_SOFT, name);
            *place = y + label.line + 4.0;
            for step in 0..STEPS {
                let on = pattern.has(voice, step);
                let color = if on { *paper } else { theme::SURFACE };
                let cell = Rect::new(middle(step) - CELL / 2.0, *place, CELL, self.high);
                canvas.rounded(cell, 8.0, color);
            }
            y += row;
        }
    }
}

/// Le bouton qui lance et arrête.
pub fn draw_toggle(canvas: &mut Canvas, place: Rect, playing: Option<bool>, pressed: bool) {
    let (kind, icon, label) = match playing {
        None => (Kind::Disabled, None, "Il faut Rustine 23"),
        Some(true) => (Kind::Main, Some(icons::PAUSE), "Arrêter"),
        Some(false) => (Kind::Main, Some(icons::PLAY), "Lancer"),
    };
    widgets::button(canvas, place, kind, icon, label, pressed);
}

/// Le numéro d'un motif. Celui qui est ouvert s'inverse, un motif vide s'efface.
fn draw_number(canvas: &mut Canvas, place: Rect, index: usize, pattern: &Pattern, open: bool) {
    let (paper, ink) = match (open, pattern.is_empty()) {
        (true, _) => (theme::TEXT, theme::BACKGROUND),
        (false, false) => (theme::SURFACE_HIGH, theme::TEXT),
        (false, true) => (theme::BACKGROUND, theme::TEXT_SOFT),
    };
    canvas.rounded(place, 8.0, paper);
    let number = (index + 1).to_string();
    let style = canvas.fitted(text::LABEL, &number, CELL - 12.0);
    canvas.centered(place, style, ink, &number);
}

/// La mesure : huit points, et la pastille sur la case qu'on entend.
pub fn draw_beat(canvas: &mut Canvas, y: f32, step: Option<usize>) {
    canvas.fill(Rect::new(0.0, y - 13.0, WIDTH, 26.0), theme::BACKGROUND);
    for index in 0..STEPS {
        let center = at(middle(index), y);
        if step == Some(index) {
            canvas.disc(center, 11.0, theme::PATCH);
        } else {
            canvas.disc(center, 4.0, theme::LINE);
        }
    }
}

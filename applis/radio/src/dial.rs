//! Le poste : son haut-parleur, la réglette et les boutons.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons, text,
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, Phase, TOUCH, Touch},
};

use crate::{engine::Signal, stations::Station};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Le poste est clair, de jour comme de nuit.
const CASE: Color = Color::Theme([0xee, 0xf2, 0xf4], [0xff; 3]);
const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
const SPEAKER: Rect = Rect::new(MARGIN, 8.0, ROOM, 330.0);
/// Trous du haut-parleur : premier centre, écart et rayon.
const HOLE: (f32, f32, f32) = (24.0, 31.0, 9.0);
const COLUMNS: u8 = 10;
const ROWS: u8 = 7;

const RULER: Rect = Rect::new(MARGIN, 354.0, ROOM, 64.0);
/// Traits de la réglette : premier, écart et nombre.
const MARK: (f32, f32) = (8.0, 7.8);
const MARKS: usize = 41;

/// Boutons : milieu de la rangée, côtés.
const MIDDLE: f32 = 482.0;
const SMALL: f32 = 56.0;
const LARGE: f32 = 88.0;
const APART: f32 = 24.0;

/// Volume : ses mots et sa piste.
const WORDS: f32 = 578.0;
const TRACK: Rect = Rect::new(MARGIN, 622.0, ROOM, 8.0);
const LOUDEST: f32 = 10.0;

/// Ce que l'utilisateur demande.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Poste suivant, ou précédent.
    Step(bool),
    /// Jouer, ou s'arrêter.
    Toggle,
    /// La réglette passe sur ce poste. Vrai quand le doigt se lève.
    Slide(usize, bool),
    /// Volume, de 0 à 10. Vrai quand le doigt se lève.
    Volume(u8, bool),
    /// Le bouton qui lève l'obstacle, ou qui ouvre la recherche.
    Help,
}

/// Ce qui empêche d'écouter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Ce Rustine ne sait pas faire jouer une appli.
    Old,
    /// Internet n'est pas accordé, ou refusé.
    Unasked,
    Refused,
    /// Aucun poste gardé.
    Empty,
}

/// Ce que montre l'écran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub stations: Vec<Station>,
    pub chosen: usize,
    pub signal: Signal,
    pub title: String,
    pub volume: u8,
    pub obstacle: Option<Obstacle>,
}

/// Ce que tient le doigt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    Button(usize),
    /// Où est l'aiguille, et le poste sous elle.
    Ruler(f32, usize),
    Volume(u8),
}

/// Le doigt, et ce qui est dessiné.
#[derive(Default)]
pub struct Dial {
    hold: Option<(usize, Hold)>,
    inside: bool,
    shown: Option<(View, Option<Hold>, bool)>,
    help: Option<Rect>,
}

/// Place d'un poste sur la réglette, parmi `count`.
#[allow(clippy::cast_precision_loss, reason = "douze postes au plus")]
fn place(index: usize, count: usize) -> f32 {
    MARK.0 + MARK.1 * mark(index, count) as f32
}

/// Trait qui porte ce poste : ils se partagent la réglette.
fn mark(index: usize, count: usize) -> usize {
    (2 * index + 1) * (MARKS - 1) / (2 * count.max(1))
}

fn nearest(x: f32, count: usize) -> usize {
    let distance = |index: &usize| (place(*index, count) - x).abs();
    let closest = (0..count).min_by(|a, b| distance(a).total_cmp(&distance(b)));
    closest.unwrap_or(0)
}

fn buttons() -> [Rect; 3] {
    let middle = WIDTH / 2.0;
    let far = LARGE / 2.0 + APART + SMALL / 2.0;
    [
        (middle - far, SMALL),
        (middle, LARGE),
        (middle + far, SMALL),
    ]
    .map(|(x, side)| Rect::new(x - side / 2.0, MIDDLE - side / 2.0, side, side))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "de 0 à 10"
)]
fn volume_at(x: f32) -> u8 {
    (widgets::slider_value(TRACK, x) * LOUDEST).round() as u8
}

/// Assez haut pour le doigt.
fn volume_zone() -> Rect {
    let y = TRACK.center().y - TOUCH / 2.0;
    Rect::new(0.0, y, WIDTH, TOUCH)
}

impl Dial {
    pub fn release(&mut self) {
        self.hold = None;
    }

    pub fn touch(&mut self, touch: Touch, count: usize) -> Option<Wish> {
        let along = (touch.at.x - RULER.x).clamp(MARK.0, RULER.w - MARK.0);
        if touch.phase == Phase::Down {
            if self.hold.is_some() {
                return None;
            }
            self.inside = true;
            let hold = if let Some(help) = self.help {
                help.contains(touch.at).then_some(Hold::Button(3))?
            } else if let Some(index) = buttons().iter().position(|b| b.contains(touch.at)) {
                Hold::Button(index)
            } else if RULER.contains(touch.at) {
                Hold::Ruler(along, nearest(along, count))
            } else if volume_zone().contains(touch.at) {
                Hold::Volume(volume_at(touch.at.x))
            } else {
                return None;
            };
            self.hold = Some((touch.finger, hold));
            return match hold {
                Hold::Ruler(_, index) => Some(Wish::Slide(index, false)),
                Hold::Volume(volume) => Some(Wish::Volume(volume, false)),
                Hold::Button(_) => None,
            };
        }
        let (finger, hold) = self.hold?;
        if finger != touch.finger {
            return None;
        }
        let up = touch.phase == Phase::Up;
        let wish = match hold {
            Hold::Button(index) => {
                let place = self.help.or_else(|| buttons().get(index).copied());
                self.inside = place.is_some_and(|place| place.contains(touch.at));
                match index {
                    _ if !up || !self.inside => None,
                    0 => Some(Wish::Step(false)),
                    1 => Some(Wish::Toggle),
                    2 => Some(Wish::Step(true)),
                    _ => Some(Wish::Help),
                }
            }
            Hold::Ruler(_, old) => {
                let index = nearest(along, count);
                self.hold = Some((finger, Hold::Ruler(along, index)));
                (up || index != old).then_some(Wish::Slide(index, up))
            }
            Hold::Volume(old) => {
                let volume = volume_at(touch.at.x);
                self.hold = Some((finger, Hold::Volume(volume)));
                (up || volume != old).then_some(Wish::Volume(volume, up))
            }
        };
        if up {
            self.hold = None;
        }
        wish
    }

    pub fn draw(&mut self, canvas: &mut Canvas, view: View, full: bool) {
        let hold = self.hold.map(|(_, hold)| hold);
        let old = self.shown.as_ref().filter(|_| !full);
        if old.is_some_and(|(shown, held, inside)| {
            (shown, held, inside) == (&view, &hold, &self.inside)
        }) {
            return;
        }
        // Le haut-parleur est le plus long à dessiner, et la réglette ne le change pas.
        let same_case = old.is_some_and(|(shown, ..)| {
            let told = |view: &View| (view.chosen, view.signal, view.title.clone());
            told(shown) == told(&view) && shown.obstacle == view.obstacle
        });
        if !same_case {
            canvas.clear(theme::BACKGROUND);
        }
        self.help = None;
        if let Some(obstacle) = view.obstacle {
            self.draw_obstacle(canvas, obstacle);
        } else {
            if same_case {
                let below = RULER.y - 8.0;
                let rest = Rect::new(0.0, below, WIDTH, canvas.height() - below);
                canvas.fill(rest, theme::BACKGROUND);
            } else {
                draw_case(canvas, &view);
            }
            draw_ruler(canvas, &view, hold);
            self.draw_buttons(canvas, &view);
            draw_volume(canvas, view.volume);
        }
        self.shown = Some((view, hold, self.inside));
    }

    fn draw_buttons(&self, canvas: &mut Canvas, view: &View) {
        let held = self.hold.filter(|_| self.inside).map(|(_, hold)| hold);
        let on = matches!(view.signal, Signal::Seeking | Signal::Heard);
        let middle = if on { icons::PAUSE } else { icons::PLAY };
        let looks = [
            (icons::BACK, theme::SURFACE, theme::TEXT),
            (middle, theme::PATCH, theme::ON_PATCH),
            (icons::OPEN, theme::SURFACE, theme::TEXT),
        ];
        for (index, (button, look)) in buttons().into_iter().zip(looks).enumerate() {
            let (icon, mut paper, mut ink) = look;
            if held == Some(Hold::Button(index)) {
                (paper, ink) = (theme::TEXT, theme::BACKGROUND);
            }
            let center = button.center();
            canvas.disc(center, button.w / 2.0, paper);
            let side = if index == 1 { 40.0 } else { 28.0 };
            let corner = at(center.x - side / 2.0, center.y - side / 2.0);
            icons::draw(canvas, &icon, corner, side, ink);
        }
    }

    fn draw_obstacle(&mut self, canvas: &mut Canvas, obstacle: Obstacle) {
        let (title, detail, button) = match obstacle {
            Obstacle::Old => (
                "Rustine 23 est nécessaire",
                "Cette version ne sait pas encore faire jouer une appli. La nouvelle se trouve \
                 dans les Réglages, à la ligne Version de Rustine.",
                None,
            ),
            Obstacle::Unasked => (
                "La radio vient d'internet",
                "Rustine attend ton accord.",
                Some("Demander l'accès"),
            ),
            Obstacle::Refused => (
                "Internet est refusé à la radio",
                "Tu peux l'autoriser dans les Réglages, à la ligne Accès à internet.",
                None,
            ),
            Obstacle::Empty => (
                "Aucun poste pour l'instant",
                "Cherche ceux que tu aimes : chacun aura son trait sur la réglette.",
                Some("Chercher un poste"),
            ),
        };
        draw_speaker(canvas);
        let place = at(MARGIN, SPEAKER.y + SPEAKER.h + 24.0);
        let used = canvas.paragraph(place, text::TITLE, theme::TEXT, title, ROOM) + 8.0;
        let place = at(MARGIN, place.y + used);
        canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, detail, ROOM);
        if let Some(label) = button {
            let place = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, ROOM, TOUCH);
            let pressed = self.hold.is_some() && self.inside;
            let icon = (obstacle == Obstacle::Empty).then_some(icons::SEARCH);
            widgets::button(canvas, place, Kind::Main, icon, label, pressed);
            self.help = Some(place);
        }
    }
}

fn draw_speaker(canvas: &mut Canvas) {
    canvas.rounded(SPEAKER, theme::RADIUS, CASE);
    let (first, step, radius) = HOLE;
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let x = SPEAKER.x + first + step * f32::from(column);
            let y = SPEAKER.y + first + step * f32::from(row);
            canvas.disc(at(x, y), radius, INK);
        }
    }
}

/// Le poste, son nom et ce qu'il joue.
fn draw_case(canvas: &mut Canvas, view: &View) {
    draw_speaker(canvas);
    let Some(station) = view.stations.get(view.chosen) else {
        return;
    };
    let words = match view.signal {
        Signal::Seeking => "Je cherche le signal",
        Signal::Unreadable => "Ce poste n'envoie pas de MP3",
        Signal::Heard if !view.title.is_empty() => &view.title,
        Signal::Silent | Signal::Heard => &station.about,
    };
    let room = ROOM - 2.0 * MARGIN;
    let name = canvas.fitted(text::TITLE, &station.name, room);
    let under = canvas.fitted(text::BODY, words, room);
    let bottom = SPEAKER.y + SPEAKER.h - 14.0;
    let x = SPEAKER.x + MARGIN;
    canvas.text(at(x, bottom - under.line), under, INK, words);
    let top = bottom - under.line - name.line;
    canvas.text(at(x, top), name, INK, &station.name);
}

fn draw_ruler(canvas: &mut Canvas, view: &View, hold: Option<Hold>) {
    let count = view.stations.len();
    let (left, top) = (RULER.x, RULER.y);
    let kept: Vec<usize> = (0..count).map(|index| mark(index, count)).collect();
    let mut x = left + MARK.0;
    for index in 0..MARKS {
        let (from, color) = if kept.contains(&index) {
            (10.0, theme::TEXT)
        } else {
            (20.0, theme::LINE)
        };
        canvas.stroke(&[at(x, top + from), at(x, top + 44.0)], 3.0, color);
        x += MARK.1;
    }
    let needle = match hold {
        Some(Hold::Ruler(x, _)) => x,
        _ => place(view.chosen, count),
    };
    let x = left + needle;
    canvas.stroke(&[at(x, top + 4.0), at(x, top + 48.0)], 4.0, theme::PATCH);
    canvas.disc(at(x, top + 50.0), 12.0, theme::PATCH);
}

fn draw_volume(canvas: &mut Canvas, volume: u8) {
    let percent = volume.min(10) * 10;
    canvas.text(at(MARGIN, WORDS), text::BODY_STRONG, theme::TEXT, "Volume");
    let figure = format!("{percent} %");
    let x = WIDTH - MARGIN - canvas.measure(text::BODY, &figure);
    canvas.text(at(x, WORDS), text::BODY, theme::TEXT_SOFT, &figure);
    widgets::slider(canvas, TRACK, percent);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_station_has_its_place_on_the_ruler() {
        for count in 1..=crate::stations::MOST {
            let marks: Vec<_> = (0..count).map(|index| mark(index, count)).collect();
            assert!(marks.is_sorted_by(|a, b| a + 2 <= *b), "{marks:?}");
            assert!(marks.iter().all(|mark| *mark < MARKS));
            for index in 0..count {
                assert_eq!(nearest(place(index, count), count), index);
            }
        }
        assert_eq!(nearest(50.0, 0), 0);
    }
}

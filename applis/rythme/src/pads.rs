//! Quatre grandes touches, à frapper à deux doigts.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons, text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

use crate::{
    beat::{Pattern, STEPS},
    grid::{VOICE, draw_toggle},
    sound::VOICES,
};

const SIDE: f32 = 158.0;
const HIGH: f32 = 196.0;
const GAP: f32 = 12.0;
/// Hauteur des points de la mesure.
pub const BEAT: f32 = 2.0 * HIGH + GAP + 32.0;

/// Ce que l'utilisateur a fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Hit(usize),
    Toggle,
    Keep,
}

#[derive(Default)]
pub struct Pads {
    /// Touche tenue par chaque doigt.
    held: Vec<(usize, usize)>,
    press: Press,
    places: Vec<Rect>,
    /// Ce qui a été frappé pendant que le motif tournait, et qui n'est pas encore gardé.
    pub played: [u8; STEPS],
}

fn pad(voice: usize) -> Rect {
    let x = if voice.is_multiple_of(2) {
        MARGIN
    } else {
        MARGIN + SIDE + GAP
    };
    let y = if voice < 2 { 8.0 } else { 8.0 + HIGH + GAP };
    Rect::new(x, y, SIDE, HIGH)
}

impl Pads {
    pub fn pressed(&self) -> (Option<usize>, usize) {
        (self.press.current(), self.held.len())
    }

    pub fn release(&mut self) {
        self.held.clear();
        self.press = Press::default();
    }

    /// Ce que garder ajouterait au motif.
    pub fn new_hits(&self, pattern: &Pattern) -> u32 {
        let steps = self.played.iter().zip(pattern.steps);
        steps.map(|(new, old)| (new & !old).count_ones()).sum()
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        // La frappe compte dès que le doigt se pose.
        if touch.phase == Phase::Down
            && let Some(voice) = (0..VOICES).find(|voice| pad(*voice).contains(touch.at))
        {
            self.held.push((touch.finger, voice));
            return Some(Choice::Hit(voice));
        }
        if touch.phase == Phase::Up {
            self.held.retain(|(finger, _)| *finger != touch.finger);
        }
        Some(match self.press.handle(touch, &self.places)? {
            0 => Choice::Toggle,
            _ => Choice::Keep,
        })
    }

    pub fn draw(&mut self, canvas: &mut Canvas, pattern: &Pattern, playing: Option<bool>) {
        canvas.clear(theme::BACKGROUND);
        for (voice, (name, paper, ink)) in VOICE.iter().enumerate() {
            let place = pad(voice);
            canvas.rounded(place, theme::RADIUS, *paper);
            let held = self.held.iter().any(|(_, held)| *held == voice);
            let (ground, color) = if held { (*ink, *paper) } else { (*paper, *ink) };
            canvas.rounded(place.inset(4.0), theme::RADIUS - 4.0, ground);
            let style = canvas.fitted(text::TITLE, name, SIDE - 28.0);
            canvas.text(at(place.x + 14.0, place.y + 14.0), style, color, name);
        }
        let new = self.new_hits(pattern);
        let words = match (playing, new) {
            (None | Some(false), 0) => {
                "Lance le motif pour jouer par-dessus, à deux doigts.".to_owned()
            }
            (Some(true), 0) => "Frappe en mesure : « Garder » l'ajoutera à la grille.".to_owned(),
            (_, 1) => "1 frappe à garder".to_owned(),
            (_, new) => format!("{new} frappes à garder"),
        };
        let room = WIDTH - 2.0 * MARGIN;
        let place = at(MARGIN, BEAT + 24.0);
        canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, &words, room);
        let [left, right] = widgets::pair(canvas.height() - MARGIN - TOUCH);
        let pressed = self.press.current();
        draw_toggle(canvas, left, playing, pressed == Some(0));
        let kind = if new > 0 {
            Kind::Secondary
        } else {
            Kind::Disabled
        };
        let icon = Some(icons::ADD);
        widgets::button(canvas, right, kind, icon, "Garder", pressed == Some(1));
        self.places = vec![left, right];
    }
}

//! Éléments communs aux écrans : toucher, boutons et jauges.

use crate::{
    canvas::{Canvas, Point, Rect, at},
    icons::{self, Icon},
    text,
    theme::{self, Rgb},
};

/// Hauteur d'un bouton, et de toute zone à toucher.
pub const TOUCH: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
}

/// Un doigt sur l'écran. Au lever, `at` est sa dernière position.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub finger: usize,
    pub phase: Phase,
    pub at: Point,
}

/// Suit l'élément pressé. Il n'agit qu'au lever, si le doigt ne l'a pas quitté.
#[derive(Debug, Default)]
pub struct Press {
    held: Option<(usize, usize)>,
    inside: bool,
}

impl Press {
    /// Élément à montrer pressé.
    pub fn current(&self) -> Option<usize> {
        self.held
            .filter(|_| self.inside)
            .map(|(_, element)| element)
    }

    /// Traite un toucher. Renvoie l'élément activé, s'il y en a un.
    pub fn handle(&mut self, touch: Touch, elements: &[Rect]) -> Option<usize> {
        match (touch.phase, self.held) {
            (Phase::Down, None) => {
                let element = elements.iter().position(|r| r.contains(touch.at))?;
                self.held = Some((touch.finger, element));
                self.inside = true;
                None
            }
            (Phase::Move | Phase::Up, Some((finger, element))) if finger == touch.finger => {
                self.inside = elements.get(element).is_some_and(|r| r.contains(touch.at));
                if touch.phase == Phase::Move {
                    return None;
                }
                self.held = None;
                self.inside.then_some(element)
            }
            _ => None,
        }
    }
}

/// Aspect d'un bouton.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Action principale : une seule par écran.
    Main,
    Secondary,
}

/// Bouton avec une icône facultative devant son libellé.
pub fn button(
    canvas: &mut Canvas,
    rect: Rect,
    kind: Kind,
    icon: Option<Icon>,
    label: &str,
    pressed: bool,
) {
    let (border, paper, ink) = match (pressed, kind) {
        (true, _) => (theme::TEXT, theme::TEXT, theme::BACKGROUND),
        (false, Kind::Main) => (theme::PATCH, theme::PATCH, theme::ON_PATCH),
        (false, Kind::Secondary) => (theme::OUTLINE, theme::BACKGROUND, theme::TEXT),
    };
    canvas.rounded(rect, theme::RADIUS, border);
    if paper != border {
        canvas.rounded(rect.inset(2.0), theme::RADIUS - 2.0, paper);
    }
    let Some(icon) = icon else {
        canvas.centered(rect, text::LABEL, ink, label);
        return;
    };
    let width = 28.0 + canvas.measure(text::LABEL, label);
    let center = rect.center();
    let left = center.x - width / 2.0;
    icons::draw(canvas, icon, at(left, center.y - 10.0), 20.0, ink);
    canvas.text(at(left + 28.0, center.y - 12.0), text::LABEL, ink, label);
}

/// Hauteur occupée par une jauge.
pub const GAUGE: f32 = 64.0;

/// Jauge : valeur à gauche, mot d'état à droite, puis la piste et sa pastille.
pub fn gauge(canvas: &mut Canvas, top: f32, percent: u8, value: &str, (state, color): (&str, Rgb)) {
    let (left, right) = (theme::MARGIN, 360.0 - theme::MARGIN);
    canvas.text(at(left, top), text::LABEL, theme::TEXT, value);
    let width = canvas.measure(text::DETAIL, state);
    canvas.text(at(right - width, top + 2.0), text::DETAIL, color, state);
    let track = Rect::new(left, top + 44.0, right - left, 12.0);
    canvas.rounded(track, 6.0, theme::SURFACE_HIGH);
    // La pastille reste entière aux deux bouts de la piste.
    let end = gauge_position(percent);
    canvas.rounded(
        Rect::new(left, track.y, (end - left).max(12.0), 12.0),
        6.0,
        theme::TEXT,
    );
    let center = at(end, track.y + 6.0);
    canvas.disc(center, 14.0, theme::BACKGROUND);
    canvas.disc(center, 10.0, theme::PATCH);
}

const GAUGE_START: f32 = theme::MARGIN + 10.0;
const GAUGE_LENGTH: f32 = 360.0 - 2.0 * GAUGE_START;

fn gauge_position(percent: u8) -> f32 {
    GAUGE_START + GAUGE_LENGTH * f32::from(percent.min(100)) / 100.0
}

/// Valeur de 0 à 1 désignée par un doigt sur une jauge.
pub fn gauge_value(x: f32) -> f32 {
    ((x - GAUGE_START) / GAUGE_LENGTH).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(finger: usize, phase: Phase, x: f32) -> Touch {
        Touch {
            finger,
            phase,
            at: at(x, 5.0),
        }
    }

    #[test]
    fn acts_on_release_unless_the_finger_left() {
        let buttons = [
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rect::new(20.0, 0.0, 10.0, 10.0),
        ];
        let mut press = Press::default();
        assert_eq!(press.handle(touch(0, Phase::Down, 25.0), &buttons), None);
        assert_eq!(press.current(), Some(1));
        // Un second doigt ne change rien.
        assert_eq!(press.handle(touch(1, Phase::Down, 5.0), &buttons), None);
        assert_eq!(press.handle(touch(1, Phase::Up, 5.0), &buttons), None);
        assert_eq!(press.handle(touch(0, Phase::Up, 26.0), &buttons), Some(1));

        press.handle(touch(0, Phase::Down, 5.0), &buttons);
        press.handle(touch(0, Phase::Move, 15.0), &buttons);
        assert_eq!(press.current(), None);
        assert_eq!(press.handle(touch(0, Phase::Up, 15.0), &buttons), None);
        assert_eq!(press.handle(touch(0, Phase::Down, 15.0), &buttons), None);
        assert_eq!(press.current(), None);
    }
}

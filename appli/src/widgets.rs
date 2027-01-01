//! Éléments communs aux écrans : toucher, boutons et jauges.

use crate::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons::{self, Icon},
    text, theme,
};

/// Hauteur d'un bouton, et de toute zone à toucher.
pub const TOUCH: f32 = 48.0;

/// Étape d'un toucher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Le doigt se pose.
    Down,
    /// Il bouge.
    Move,
    /// Il se lève.
    Up,
}

/// Un doigt sur l'écran. Au lever, `at` est sa dernière position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// Numéro du doigt.
    pub finger: usize,
    /// Ce qu'il fait.
    pub phase: Phase,
    /// Sa position.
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
    #[must_use]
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
    /// Action courante.
    Secondary,
    /// Action qui perd quelque chose.
    Danger,
    /// Action impossible pour l'instant. À l'écran qui l'affiche d'ignorer les touchers.
    Disabled,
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
        (false, Kind::Danger) => (theme::DANGER, theme::BACKGROUND, theme::DANGER),
        (false, Kind::Disabled) => (theme::SURFACE_HIGH, theme::SURFACE_HIGH, theme::TEXT_SOFT),
    };
    canvas.rounded(rect, theme::RADIUS, border);
    if paper != border {
        canvas.rounded(rect.inset(2.0), theme::RADIUS - 2.0, paper);
    }
    let space = if icon.is_some() { 28.0 } else { 0.0 };
    let style = canvas.fitted(text::LABEL, label, rect.w - 24.0 - space);
    let Some(icon) = icon else {
        canvas.centered(rect, style, ink, label);
        return;
    };
    let width = space + canvas.measure(style, label);
    let center = rect.center();
    let left = center.x - width / 2.0;
    icons::draw(canvas, &icon, at(left, center.y - 10.0), 20.0, ink);
    let top = center.y - style.line / 2.0;
    canvas.text(at(left + space, top), style, ink, label);
}

/// Places de deux boutons côte à côte.
#[must_use]
pub fn pair(top: f32) -> [Rect; 2] {
    let width = (WIDTH - 2.0 * theme::MARGIN - 12.0) / 2.0;
    [theme::MARGIN, theme::MARGIN + width + 12.0].map(|x| Rect::new(x, top, width, TOUCH))
}

/// Hauteur des onglets.
pub const TABS: f32 = 64.0;

/// Places de `count` onglets, en bas de l'écran.
#[must_use]
pub fn tab_places(count: u8, height: f32) -> Vec<Rect> {
    let width = (WIDTH - 2.0 * theme::MARGIN) / f32::from(count.max(1));
    (0..count)
        .map(|index| {
            let x = theme::MARGIN + width * f32::from(index);
            Rect::new(x, height - TABS, width, TABS)
        })
        .collect()
}

/// Onglets, en bas de l'écran. Une pastille marque celui qui est choisi.
pub fn tabs(canvas: &mut Canvas, places: &[Rect], names: &[&str], chosen: usize) {
    let top = canvas.height() - TABS;
    canvas.fill(Rect::new(0.0, top, WIDTH, TABS), theme::BACKGROUND);
    canvas.fill(Rect::new(0.0, top, WIDTH, 1.0), theme::LINE);
    for (index, (place, name)) in places.iter().zip(names).enumerate() {
        let style = canvas.fitted(text::LABEL, name, place.w - 24.0);
        if index != chosen {
            canvas.centered(*place, style, theme::TEXT_SOFT, name);
            continue;
        }
        let center = place.center();
        let left = center.x - f32::midpoint(18.0, canvas.measure(style, name));
        canvas.disc(at(left + 5.0, center.y), 5.0, theme::PATCH);
        let top = center.y - style.line / 2.0;
        canvas.text(at(left + 18.0, top), style, theme::TEXT, name);
    }
}

/// Largeur et hauteur d'un interrupteur.
pub const SWITCH: (f32, f32) = (56.0, 32.0);

/// Interrupteur, dont `corner` est le coin haut gauche. La ligne qui le contient dit aussi
/// son état en toutes lettres.
pub fn switch(canvas: &mut Canvas, corner: Point, on: bool) {
    let track = Rect::new(corner.x, corner.y, SWITCH.0, SWITCH.1);
    let border = if on { theme::TEXT } else { theme::OUTLINE };
    canvas.rounded(track, track.h / 2.0, border);
    let inside = track.inset(2.0);
    canvas.rounded(inside, inside.h / 2.0, theme::SURFACE_HIGH);
    let middle = corner.y + SWITCH.1 / 2.0;
    if on {
        canvas.disc(at(corner.x + 40.0, middle), 12.0, theme::PATCH);
    } else {
        let center = at(corner.x + 16.0, middle);
        canvas.disc(center, 10.0, theme::OUTLINE);
        canvas.disc(center, 8.0, theme::SURFACE_HIGH);
    }
}

/// Niveau à lire : une piste, sans pastille, car rien ne s'y fait glisser.
pub fn level(canvas: &mut Canvas, track: Rect, percent: u8) {
    let radius = track.h / 2.0;
    canvas.rounded(track, radius, theme::SURFACE_HIGH);
    if percent > 0 {
        let width = track.w * f32::from(percent.min(100)) / 100.0;
        let filled = Rect::new(track.x, track.y, width.max(track.h), track.h);
        canvas.rounded(filled, radius, theme::TEXT);
    }
}

/// Rayon de la pastille d'un curseur.
const KNOB: f32 = 10.0;

/// Curseur : la pastille se fait glisser le long de la piste.
pub fn slider(canvas: &mut Canvas, track: Rect, percent: u8) {
    level(canvas, track, 0);
    // La pastille reste entière aux deux bouts de la piste.
    let end = track.x + KNOB + (track.w - 2.0 * KNOB) * f32::from(percent.min(100)) / 100.0;
    let filled = Rect::new(track.x, track.y, end - track.x, track.h);
    canvas.rounded(filled, track.h / 2.0, theme::TEXT);
    let center = at(end, track.center().y);
    canvas.disc(center, KNOB + 4.0, theme::BACKGROUND);
    canvas.disc(center, KNOB, theme::PATCH);
}

/// Valeur de 0 à 1 désignée par un doigt sur un curseur.
#[must_use]
pub fn slider_value(track: Rect, x: f32) -> f32 {
    ((x - track.x - KNOB) / (track.w - 2.0 * KNOB)).clamp(0.0, 1.0)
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

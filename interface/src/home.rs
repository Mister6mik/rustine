//! Écran d'accueil : l'heure en grand, puis les applis à portée de pouce.

use crate::{
    app::{App, BAR},
    phone::{Phone, Stop},
};
use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    clock::Clock,
    icons, text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

const TILE: (f32, f32) = (158.0, 112.0);
const GAP: f32 = 12.0;
/// Tuiles par page : au-delà, on glisse vers la page suivante.
const PAGE: usize = 8;
/// Distance horizontale à parcourir pour changer de page.
const SWIPE: f32 = 60.0;

/// Ce que l'utilisateur a choisi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Open(usize),
    Stop(Stop),
}

/// Ce qui est affiché. L'écran est redessiné quand cela change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    clock: Clock,
    pressed: Option<usize>,
    running: Vec<bool>,
    page: usize,
}

/// L'écran d'accueil.
#[derive(Default)]
pub struct Home {
    press: Press,
    shown: Option<Shown>,
    /// Places des tuiles puis des deux boutons, connues au premier dessin.
    places: Vec<Rect>,
    page: usize,
    pages: usize,
    /// Doigt posé, et où.
    start: Option<(usize, f32)>,
}

impl Home {
    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        let chosen = self.press.handle(touch, &self.places);
        match (touch.phase, self.start) {
            (Phase::Down, None) => self.start = Some((touch.finger, touch.at.x)),
            (Phase::Up, Some((finger, start))) if finger == touch.finger => {
                self.start = None;
                let moved = touch.at.x - start;
                if moved <= -SWIPE && self.page + 1 < self.pages {
                    self.page += 1;
                    return None;
                }
                if moved >= SWIPE && self.page > 0 {
                    self.page -= 1;
                    return None;
                }
            }
            _ => {}
        }
        let chosen = chosen?;
        let tiles = self.places.len().saturating_sub(2);
        Some(match chosen.checked_sub(tiles) {
            None => Choice::Open(self.page * PAGE + chosen),
            Some(0) => Choice::Stop(Stop::Reboot),
            Some(_) => Choice::Stop(Stop::PowerOff),
        })
    }

    pub fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, apps: &[Box<dyn App>], full: bool) {
        self.pages = apps.len().div_ceil(PAGE).max(1);
        self.page = self.page.min(self.pages - 1);
        let shown = Shown {
            page: self.page,
            clock: phone.status.clock,
            pressed: self.press.current(),
            running: apps.iter().map(|app| app.is_running()).collect(),
        };
        if !full && self.shown.as_ref() == Some(&shown) {
            return;
        }
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, BAR, WIDTH, height - BAR), theme::BACKGROUND);
        let clock = &shown.clock;
        canvas.text(
            at(MARGIN, BAR + 48.0),
            text::HOUR,
            theme::TEXT,
            &clock.time(),
        );
        let date = at(MARGIN, BAR + 136.0);
        canvas.text(date, text::LABEL, theme::TEXT_SOFT, &clock.date());

        let apps: Vec<_> = apps.iter().skip(self.page * PAGE).take(PAGE).collect();
        self.places = places(apps.len(), height);
        for (index, rect) in self.places.iter().enumerate() {
            let pressed = shown.pressed == Some(index);
            match apps.get(index) {
                Some(app) => tile(canvas, *rect, app.as_ref(), pressed),
                None if index == apps.len() => {
                    let icon = Some(icons::REBOOT);
                    widgets::button(canvas, *rect, Kind::Secondary, icon, "Redémarrer", pressed);
                }
                None => {
                    let icon = Some(icons::POWER_OFF);
                    widgets::button(canvas, *rect, Kind::Secondary, icon, "Éteindre", pressed);
                }
            }
        }
        self.dots(canvas, height);
        self.shown = Some(shown);
    }
}

impl Home {
    /// Un point par page, entre les tuiles et les boutons.
    fn dots(&self, canvas: &mut Canvas, height: f32) {
        if self.pages < 2 {
            return;
        }
        let y = height - MARGIN - TOUCH - 12.0;
        // Il n'y aura jamais assez de pages pour perdre en précision.
        #[allow(clippy::cast_precision_loss)]
        let x = |page: usize| WIDTH / 2.0 + 16.0 * (page as f32 - (self.pages - 1) as f32 / 2.0);
        for page in 0..self.pages {
            let (radius, color) = if page == self.page {
                (5.0, theme::PATCH)
            } else {
                (3.0, theme::OUTLINE)
            };
            canvas.disc(at(x(page), y), radius, color);
        }
    }
}

fn tile(canvas: &mut Canvas, rect: Rect, app: &dyn App, pressed: bool) {
    let (paper, ink) = if pressed {
        (theme::TEXT, theme::BACKGROUND)
    } else {
        (theme::SURFACE, theme::TEXT)
    };
    canvas.rounded(rect, theme::RADIUS, paper);
    let inner = rect.inset(MARGIN);
    icons::draw(canvas, &app.icon(), at(inner.x, inner.y), 28.0, ink);
    let name = at(inner.x, inner.y + inner.h - text::LABEL.line);
    canvas.text(name, text::LABEL, ink, app.name());
    if app.is_running() {
        // La pastille mord le coin, comme dans le logo.
        let center = at(rect.x + rect.w - 12.0, rect.y + 12.0);
        canvas.disc(center, 18.0, theme::BACKGROUND);
        canvas.disc(center, 12.0, theme::PATCH);
    }
}

/// Places des tuiles, remplies depuis le bas, puis des deux boutons.
fn places(tiles: usize, height: f32) -> Vec<Rect> {
    let buttons = height - MARGIN - TOUCH;
    let bottom = buttons - 24.0;
    let mut row_top = bottom + GAP;
    for _ in 0..tiles.div_ceil(2) {
        row_top -= TILE.1 + GAP;
    }
    let right = MARGIN + TILE.0 + GAP;
    let mut places = Vec::new();
    for index in 0..tiles {
        let x = if index % 2 == 0 { MARGIN } else { right };
        places.push(Rect::new(x, row_top, TILE.0, TILE.1));
        if index % 2 == 1 {
            row_top += TILE.1 + GAP;
        }
    }
    places.extend([MARGIN, right].map(|x| Rect::new(x, buttons, TILE.0, TOUCH)));
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_from_the_bottom() {
        let all = places(3, 780.0);
        assert_eq!(all.len(), 5);
        assert_eq!(all.first(), Some(&Rect::new(16.0, 456.0, 158.0, 112.0)));
        assert_eq!(all.get(2), Some(&Rect::new(16.0, 580.0, 158.0, 112.0)));
        assert_eq!(all.last(), Some(&Rect::new(186.0, 716.0, 158.0, 48.0)));
    }
}

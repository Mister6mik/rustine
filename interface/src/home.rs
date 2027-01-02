//! Écran d'accueil : l'heure en grand, puis les applis à portée de pouce.

use std::time::{Duration, Instant};

use crate::{
    app::{App, BAR},
    phone::Phone,
};
use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    clock::Clock,
    icons, text,
    theme::{self, MARGIN},
    widgets::{Phase, Press, Touch},
};

const TILE: (f32, f32) = (158.0, 112.0);
const GAP: f32 = 12.0;
/// Tuiles par page : au-delà, on glisse vers la page suivante.
const PAGE: usize = 8;
/// Distance horizontale à parcourir pour changer de page.
const SWIPE: f32 = 60.0;

/// Temps à garder le doigt sur une tuile ouverte pour fermer son appli.
const HOLD: Duration = Duration::from_millis(500);

/// Ce que l'utilisateur veut faire d'une appli, par son numéro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Open(usize),
    Close(usize),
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
    /// Places des tuiles, connues au premier dessin.
    places: Vec<Rect>,
    page: usize,
    pages: usize,
    /// Doigt posé, et où.
    start: Option<(usize, f32)>,
    /// Tuile tenue, et moment où son appli se ferme.
    held: Option<(usize, Instant)>,
}

impl Home {
    /// Traite un toucher. Renvoie l'appli à ouvrir.
    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        let chosen = self.press.handle(touch, &self.places);
        let pressed = self.press.current();
        if self.held.map(|(index, _)| index) != pressed {
            self.held = pressed.map(|index| (index, Instant::now() + HOLD));
        }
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
        Some(Choice::Open(self.page * PAGE + chosen?))
    }

    /// Place de la tuile de cette appli, si elle est affichée.
    pub fn place(&self, index: usize) -> Option<Rect> {
        let index = index.checked_sub(self.page * PAGE)?;
        self.places.get(index).copied()
    }

    /// Moment où `tick` doit être appelé.
    pub fn deadline(&self) -> Option<Instant> {
        self.held.map(|(_, when)| when)
    }

    /// Renvoie l'appli à fermer, si sa tuile est tenue assez longtemps.
    pub fn tick(&mut self, apps: &[Box<dyn App>]) -> Option<Choice> {
        let (index, when) = self.held?;
        if when > Instant::now() {
            return None;
        }
        self.held = None;
        let index = self.page * PAGE + index;
        apps.get(index).filter(|app| app.is_running())?;
        // Lever le doigt ne doit plus ouvrir l'appli.
        self.release();
        Some(Choice::Close(index))
    }

    /// Oublie les doigts posés.
    pub fn release(&mut self) {
        self.press = Press::default();
        self.start = None;
        self.held = None;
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
        draw_clock(canvas, &shown.clock);

        let apps: Vec<_> = apps.iter().skip(self.page * PAGE).take(PAGE).collect();
        self.places = places(apps.len(), self.bottom(height));
        for (index, (rect, app)) in self.places.iter().zip(apps).enumerate() {
            let pressed = shown.pressed == Some(index);
            tile(canvas, *rect, app.as_ref(), pressed);
        }
        self.dots(canvas, height);
        self.shown = Some(shown);
    }
}

impl Home {
    /// Bas des tuiles. Les points des pages prennent un peu de place.
    fn bottom(&self, height: f32) -> f32 {
        height - MARGIN - if self.pages > 1 { 16.0 } else { 0.0 }
    }

    /// Un point par page, sous les tuiles.
    fn dots(&self, canvas: &mut Canvas, height: f32) {
        if self.pages < 2 {
            return;
        }
        let y = height - MARGIN;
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

/// L'heure en grand et la date. Renvoie le bas de la date.
pub fn draw_clock(canvas: &mut Canvas, clock: &Clock) -> f32 {
    let hour = at(MARGIN, BAR + 48.0);
    canvas.text(hour, text::HOUR, theme::TEXT, &clock.time());
    let date = at(MARGIN, BAR + 136.0);
    let day = clock.date();
    let style = canvas.fitted(text::LABEL, &day, WIDTH - 2.0 * MARGIN);
    canvas.text(date, style, theme::TEXT_SOFT, &day);
    date.y + style.line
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
    let style = canvas.fitted(text::TILE, app.name(), inner.w);
    let name = at(inner.x, inner.y + inner.h - style.line);
    canvas.text(name, style, ink, app.name());
    if app.is_running() {
        // La pastille mord le coin, comme dans le logo.
        let center = at(rect.x + rect.w - 12.0, rect.y + 12.0);
        canvas.disc(center, 18.0, theme::BACKGROUND);
        canvas.disc(center, 12.0, theme::PATCH);
    }
}

/// Places des tuiles, remplies depuis `bottom`.
fn places(tiles: usize, bottom: f32) -> Vec<Rect> {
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
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_from_the_bottom() {
        let all = places(3, 764.0);
        assert_eq!(all.len(), 3);
        assert_eq!(all.first(), Some(&Rect::new(16.0, 528.0, 158.0, 112.0)));
        assert_eq!(all.last(), Some(&Rect::new(16.0, 652.0, 158.0, 112.0)));
    }
}

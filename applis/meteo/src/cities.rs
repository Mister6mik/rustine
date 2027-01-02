//! Les villes choisies à la main, cinq au plus, et l'écran qui les montre.

use std::{fs, io, path::PathBuf};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    file, icons,
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, TOUCH, Touch},
};
use serde::{Deserialize, Serialize};

use crate::{
    forecast::{Forecast, degrees},
    page::summary,
    source::Place,
};

/// Villes gardées au plus.
const MOST: usize = 5;
/// Hauteur d'une ville dans la liste.
const ROW: f32 = 72.0;
const ROOM: f32 = WIDTH - 2.0 * MARGIN;

/// Une ville, et sa dernière prévision.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct City {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    /// Quand la prévision est arrivée, en secondes depuis 1970.
    pub received: i64,
    pub forecast: Option<Forecast>,
}

/// Les villes, et celle qui est affichée.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct Kept {
    chosen: usize,
    cities: Vec<City>,
}

/// Les villes, et leur fichier.
pub struct Cities {
    path: PathBuf,
    kept: Kept,
}

impl Cities {
    pub fn open(path: PathBuf) -> Self {
        // Un fichier absent ou abîmé : on repart sans ville.
        let text = fs::read(&path).unwrap_or_default();
        let kept = serde_json::from_slice(&text).unwrap_or_default();
        Self { path, kept }
    }

    fn save(&self) {
        let text = serde_json::to_vec(&self.kept).map_err(io::Error::from);
        if let Err(e) = text.and_then(|text| file::replace(&self.path, &text)) {
            eprintln!("villes : {e}");
        }
    }

    pub fn all(&self) -> &[City] {
        &self.kept.cities
    }

    pub fn is_full(&self) -> bool {
        self.kept.cities.len() >= MOST
    }

    pub fn chosen(&self) -> Option<&City> {
        self.kept.cities.get(self.kept.chosen)
    }

    pub fn choose(&mut self, index: usize) {
        self.kept.chosen = index.min(self.kept.cities.len().saturating_sub(1));
        self.save();
    }

    /// Ajoute une ville et l'affiche. Une ville déjà là est seulement affichée.
    pub fn add(&mut self, place: Place) {
        let same = |city: &City| {
            (city.latitude - place.latitude).abs() < 1e-4
                && (city.longitude - place.longitude).abs() < 1e-4
        };
        let index = self.kept.cities.iter().position(same).unwrap_or_else(|| {
            self.kept.cities.truncate(MOST - 1);
            self.kept.cities.push(City {
                name: place.name,
                latitude: place.latitude,
                longitude: place.longitude,
                received: 0,
                forecast: None,
            });
            self.kept.cities.len() - 1
        });
        self.choose(index);
    }

    fn remove(&mut self, index: usize) {
        if index < self.kept.cities.len() {
            self.kept.cities.remove(index);
            let chosen = self.kept.chosen;
            self.choose(if index < chosen { chosen - 1 } else { chosen });
        }
    }

    /// Range une prévision, si sa ville est toujours là.
    pub fn receive(&mut self, (latitude, longitude): (f64, f64), forecast: Forecast, now: i64) {
        let coordinates = (latitude.to_bits(), longitude.to_bits());
        let same =
            |city: &&mut City| (city.latitude.to_bits(), city.longitude.to_bits()) == coordinates;
        if let Some(city) = self.kept.cities.iter_mut().find(same) {
            (city.forecast, city.received) = (Some(forecast), now);
            self.save();
        }
    }
}

/// Ce que l'écran des villes demande.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Afficher la ville choisie.
    Open,
    Add,
}

/// L'écran des villes.
#[derive(Default)]
pub struct List {
    /// Un appui retire une ville, au lieu de l'afficher.
    pub removing: bool,
    scroll: Scroll,
    window: Rect,
    height: f32,
    rows: Vec<Rect>,
    /// Bouton « Ajouter une ville », à sa place dans la page.
    button: Option<Rect>,
    shown: Option<(f32, Option<Point>, bool)>,
}

impl List {
    pub fn release(&mut self) {
        self.scroll.release();
    }

    pub fn touch(&mut self, touch: Touch, cities: &mut Cities) -> Option<Wish> {
        let point = self.scroll.touch(touch, self.window, self.height)?;
        if self.button.is_some_and(|button| button.contains(point)) {
            return Some(Wish::Add);
        }
        let index = self.rows.iter().position(|row| row.contains(point))?;
        if self.removing {
            cities.remove(index);
            self.removing = !cities.all().is_empty();
            self.shown = None;
            return None;
        }
        cities.choose(index);
        Some(Wish::Open)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, cities: &Cities, now: i64, full: bool) {
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        let state = Some((offset, held, self.removing));
        if !full && self.shown == state {
            return;
        }
        self.shown = state;
        self.window = Rect::new(0.0, 0.0, WIDTH, canvas.height());
        canvas.clear(theme::BACKGROUND);
        self.rows.clear();

        let mut y = 8.0;
        let (label, detail) = (canvas.line(text::LABEL), canvas.line(text::DETAIL));
        let row = ROW.max(label + detail + 20.0);
        let all: f32 = cities.all().iter().map(|_| row).sum();
        let paper = Rect::new(MARGIN, y - offset, ROOM, all);
        if all > 0.0 {
            canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        }
        for (index, city) in cities.all().iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, row);
            let pressed = held.is_some_and(|point| place.contains(point));
            let shown = Rect {
                y: y - offset,
                ..place
            };
            if index > 0 {
                canvas.fill(Rect { h: 1.0, ..shown }, theme::LINE);
            }
            let chosen = index == cities.kept.chosen && !self.removing;
            self.draw_city(canvas, city, shown, (pressed, chosen), now);
            self.rows.push(place);
            y += row;
        }
        if !cities.all().is_empty() {
            y += 24.0;
        }
        let words = if self.removing {
            "Touche une ville pour la retirer."
        } else if cities.is_full() {
            "Cinq villes au plus. Retires-en une pour en ajouter une autre."
        } else {
            "Rustine ne te localise pas. Il connaît seulement les villes que tu ajoutes."
        };
        let place = at(MARGIN, y - offset);
        y += canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, words, ROOM) + 24.0;
        self.button = None;
        if !self.removing && !cities.is_full() {
            // En bas, sous le pouce, s'il reste de la place.
            let top = y.max(canvas.height() - MARGIN - TOUCH);
            let place = Rect::new(MARGIN, top, ROOM, TOUCH);
            let pressed = held.is_some_and(|point| place.contains(point));
            let shown = Rect {
                y: top - offset,
                ..place
            };
            let label = "Ajouter une ville";
            widgets::button(canvas, shown, Kind::Main, Some(icons::ADD), label, pressed);
            self.button = Some(place);
            y = top + TOUCH;
        }
        self.height = y + MARGIN;
    }

    fn draw_city(
        &self,
        canvas: &mut Canvas,
        city: &City,
        place: Rect,
        (pressed, chosen): (bool, bool),
        now: i64,
    ) {
        let (ink, soft) = if pressed {
            canvas.rounded(place, theme::RADIUS, theme::TEXT);
            (theme::BACKGROUND, theme::BACKGROUND)
        } else {
            (theme::TEXT, theme::TEXT_SOFT)
        };
        let middle = place.y + place.h / 2.0;
        let mut x = place.x + MARGIN;
        if chosen {
            canvas.disc(at(x + 5.0, middle), 5.0, theme::PATCH);
            x += 22.0;
        }
        let known = summary(city.forecast.as_ref(), city.received, now);
        let icon = known.map_or(icons::CLOUD, |(sky, _)| sky.icon());
        icons::draw(canvas, &icon, at(x, middle - 12.0), 24.0, ink);
        x += 40.0;
        let mut right = place.x + place.w - MARGIN;
        if self.removing {
            right -= 24.0;
            icons::draw(canvas, &icons::TRASH, at(right, middle - 12.0), 24.0, ink);
        } else if let Some((_, temperature)) = known {
            let figure = degrees(temperature);
            right -= canvas.measure(text::TITLE, &figure);
            let top = middle - canvas.line(text::TITLE) / 2.0;
            canvas.text(at(right, top), text::TITLE, ink, &figure);
        }
        let room = right - 12.0 - x;
        let style = canvas.fitted(text::LABEL, &city.name, room);
        let state = known.map_or("Pas encore reçue", |(sky, _)| sky.name());
        let detail = canvas.line(text::DETAIL);
        let top = middle - f32::midpoint(style.line, detail);
        canvas.text(at(x, top), style, ink, &city.name);
        canvas.text(at(x, top + style.line), text::DETAIL, soft, state);
    }
}

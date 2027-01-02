//! Les postes gardés, en liste.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons,
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, TOUCH, Touch},
};

use crate::stations::{MOST, Station, Stations};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const ROW: f32 = 64.0;

/// Ce que l'écran des postes demande.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Listen(usize),
    Remove(usize),
    Search,
}

#[derive(Default)]
pub struct List {
    /// Un appui retire un poste, au lieu de l'écouter.
    pub removing: bool,
    scroll: Scroll,
    window: Rect,
    height: f32,
    rows: Vec<Rect>,
    /// « Chercher un poste », en bas de l'écran.
    button: Option<Rect>,
    shown: Option<(f32, Option<Point>, bool)>,
}

impl List {
    pub fn release(&mut self) {
        self.scroll.release();
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Wish> {
        let point = self.scroll.touch(touch, self.window, self.height)?;
        if self.button.is_some_and(|button| button.contains(point)) {
            return Some(Wish::Search);
        }
        let index = self.rows.iter().position(|row| row.contains(point))?;
        Some(if self.removing {
            Wish::Remove(index)
        } else {
            Wish::Listen(index)
        })
    }

    /// `on` : le poste choisi joue.
    pub fn draw(&mut self, canvas: &mut Canvas, stations: &Stations, on: bool, full: bool) {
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
        let all: f32 = stations.all().iter().map(|_| row).sum();
        let paper = Rect::new(MARGIN, y - offset, ROOM, all);
        canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        for (index, station) in stations.all().iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, row);
            let shown = Rect {
                y: y - offset,
                ..place
            };
            if index > 0 {
                canvas.fill(Rect { h: 1.0, ..shown }, theme::LINE);
            }
            let pressed = held.is_some_and(|point| place.contains(point));
            let active = on && index == stations.index() && !self.removing;
            self.draw_station(canvas, station, shown, (pressed, active));
            self.rows.push(place);
            y += row;
        }
        y += 24.0;
        let full_up = format!("{MOST} postes au plus. Retires-en un pour en ajouter un autre.");
        let words = if self.removing {
            "Touche un poste pour le retirer."
        } else if stations.is_full() {
            &full_up
        } else {
            ""
        };
        if !words.is_empty() {
            let place = at(MARGIN, y - offset);
            y += canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, words, ROOM) + 24.0;
        }
        self.button = None;
        if !self.removing && !stations.is_full() {
            // En bas, sous le pouce, s'il reste de la place.
            let top = y.max(canvas.height() - MARGIN - TOUCH);
            let place = Rect::new(MARGIN, top, ROOM, TOUCH);
            let pressed = held.is_some_and(|point| place.contains(point));
            let shown = Rect {
                y: top - offset,
                ..place
            };
            let icon = Some(icons::SEARCH);
            widgets::button(
                canvas,
                shown,
                Kind::Main,
                icon,
                "Chercher un poste",
                pressed,
            );
            self.button = Some(place);
            y = top + TOUCH;
        }
        self.height = y + MARGIN;
    }

    fn draw_station(
        &self,
        canvas: &mut Canvas,
        station: &Station,
        place: Rect,
        (pressed, active): (bool, bool),
    ) {
        let (ink, soft) = if pressed {
            canvas.rounded(place, theme::RADIUS, theme::TEXT);
            (theme::BACKGROUND, theme::BACKGROUND)
        } else {
            (theme::TEXT, theme::TEXT_SOFT)
        };
        let middle = place.center().y;
        let mut x = place.x + MARGIN;
        if active {
            canvas.disc(at(x + 5.0, middle), 5.0, theme::PATCH);
            x += 22.0;
        }
        let mut right = place.x + place.w - MARGIN;
        if self.removing {
            right -= 24.0;
            icons::draw(canvas, &icons::TRASH, at(right, middle - 12.0), 24.0, ink);
            right -= 12.0;
        }
        let words = if active {
            "En ce moment"
        } else {
            &station.about
        };
        let name = canvas.fitted(text::LABEL, &station.name, right - x);
        let under = canvas.fitted(text::DETAIL, words, right - x);
        let height = if words.is_empty() { 0.0 } else { under.line };
        let top = middle - f32::midpoint(name.line, height);
        canvas.text(at(x, top), name, ink, &station.name);
        canvas.text(at(x, top + name.line), under, soft, words);
    }
}

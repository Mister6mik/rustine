//! La collection, et les titres d'un disque.

use std::sync::Arc;

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::Touch,
};

use crate::{
    library::{Disc, Library},
    player,
    sleeve::{self, SMALL},
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const COLUMN: f32 = 158.0;
const GAP: f32 = 12.0;
const ROW: f32 = 56.0;

/// Ce qui suit le doigt dans les deux listes.
#[derive(Default)]
struct Page {
    scroll: Scroll,
    window: Rect,
    height: f32,
    places: Vec<Rect>,
    shown: Option<(f32, Option<Point>)>,
}

impl Page {
    fn touch(&mut self, touch: Touch) -> Option<usize> {
        let point = self.scroll.touch(touch, self.window, self.height)?;
        self.places.iter().position(|place| place.contains(point))
    }

    /// Prépare le dessin. `None` si rien n'a changé.
    fn start(&mut self, canvas: &mut Canvas, full: bool) -> Option<(f32, Option<Point>)> {
        let state = (self.scroll.offset(), self.scroll.held());
        if !full && self.shown == Some(state) {
            return None;
        }
        self.shown = Some(state);
        self.window = Rect::new(0.0, 0.0, WIDTH, canvas.height());
        self.places.clear();
        canvas.clear(theme::BACKGROUND);
        Some(state)
    }
}

/// Tous les disques.
#[derive(Default)]
pub struct Shelf(Page);

impl Shelf {
    pub fn release(&mut self) {
        self.0.scroll.release();
    }

    /// Le disque touché.
    pub fn touch(&mut self, touch: Touch) -> Option<usize> {
        self.0.touch(touch)
    }

    /// `playing` : le disque qui joue.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        library: &Library,
        playing: Option<&str>,
        full: bool,
    ) {
        let Some((offset, held)) = self.0.start(canvas, full) else {
            return;
        };
        let (name, under) = (canvas.sized(text::BODY_STRONG), canvas.sized(text::DETAIL));
        let row = SMALL + 8.0 + name.line + under.line;
        let mut y = MARGIN;
        for pair in library.discs().unwrap_or_default().chunks(2) {
            for (disc, x) in pair.iter().zip([MARGIN, MARGIN + COLUMN + GAP]) {
                let place = Rect::new(x, y, COLUMN, row);
                self.0.places.push(place);
                let top = y - offset;
                if top > canvas.height() || top + row < 0.0 {
                    continue;
                }
                let pressed = held.is_some_and(|point| place.contains(point));
                let (ink, soft) = if pressed {
                    let frame = Rect::new(x - 6.0, top - 6.0, COLUMN + 12.0, row + 12.0);
                    canvas.rounded(frame, theme::RADIUS, theme::TEXT);
                    (theme::BACKGROUND, theme::BACKGROUND)
                } else {
                    (theme::TEXT, theme::TEXT_SOFT)
                };
                sleeve::draw_record(canvas, at(x + 100.0, top + SMALL / 2.0), 56.0);
                let cover = library.cover(&disc.title).map(AsRef::as_ref);
                sleeve::draw_sleeve(canvas, at(x, top), SMALL, &disc.title, cover);
                if playing == Some(&*disc.title) {
                    let corner = at(x + SMALL - 8.0, top + 16.0);
                    canvas.disc(corner, 15.0, theme::BACKGROUND);
                    canvas.disc(corner, 11.0, theme::PATCH);
                }
                let words = canvas.shortened(name, &disc.title, COLUMN);
                canvas.text(at(x, top + SMALL + 8.0), name, ink, &words);
                let words = canvas.shortened(under, &disc.artist, COLUMN);
                let line = at(x, top + SMALL + 8.0 + name.line);
                canvas.text(line, under, soft, &words);
            }
            y += row + 16.0;
        }
        self.0.height = y;
    }
}

/// Les titres d'un disque.
pub struct Tracks {
    pub disc: Arc<Disc>,
    page: Page,
}

impl Tracks {
    pub fn new(disc: Arc<Disc>) -> Self {
        let page = Page::default();
        Self { disc, page }
    }

    pub fn release(&mut self) {
        self.page.scroll.release();
    }

    /// Le titre touché.
    pub fn touch(&mut self, touch: Touch) -> Option<usize> {
        self.page.touch(touch)
    }

    /// `active` : le titre en cours.
    pub fn draw(&mut self, canvas: &mut Canvas, active: usize, full: bool) {
        let Some((offset, held)) = self.page.start(canvas, full) else {
            return;
        };
        let (name, under) = (canvas.sized(text::LABEL), canvas.sized(text::DETAIL));
        let row = ROW.max(name.line + under.line + 12.0);
        let all: f32 = self.disc.tracks.iter().map(|_| row).sum();
        let mut y = 8.0;
        let paper = Rect::new(MARGIN, y - offset, ROOM, all);
        canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        for (index, track) in self.disc.tracks.iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, row);
            self.page.places.push(place);
            let shown = Rect::new(MARGIN, y - offset, ROOM, row);
            y += row;
            if shown.y > canvas.height() || shown.y + row < 0.0 {
                continue;
            }
            if index > 0 {
                canvas.fill(Rect { h: 1.0, ..shown }, theme::LINE);
            }
            let (ink, soft) = if held.is_some_and(|point| place.contains(point)) {
                canvas.rounded(shown, theme::RADIUS, theme::TEXT);
                (theme::BACKGROUND, theme::BACKGROUND)
            } else {
                (theme::TEXT, theme::TEXT_SOFT)
            };
            let middle = shown.center().y;
            let mut x = shown.x + MARGIN;
            if index == active {
                canvas.disc(at(x + 5.0, middle), 5.0, theme::PATCH);
                x += 22.0;
            }
            let length = player::clock(track.seconds);
            let right = shown.x + ROOM - MARGIN - canvas.measure_figures(under, &length);
            if track.seconds > 0 {
                let line = at(right, middle - under.line / 2.0);
                canvas.figures(line, under, soft, &length);
            }
            let room = right - 12.0 - x;
            // L'artiste seulement s'il change d'un titre à l'autre.
            let artist = Some(&track.artist)
                .filter(|artist| **artist != self.disc.artist && **artist != self.disc.title);
            let artist = artist.map_or("", |artist| artist);
            let height = if artist.is_empty() { 0.0 } else { under.line };
            let top = middle - f32::midpoint(name.line, height);
            let words = canvas.shortened(name, &track.title, room);
            canvas.text(at(x, top), name, ink, &words);
            let words = canvas.shortened(under, artist, room);
            canvas.text(at(x, top + name.line), under, soft, &words);
        }
        self.page.height = y + MARGIN;
    }
}

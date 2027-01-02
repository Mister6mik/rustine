//! Ajouter une ville : on tape son nom, et on choisit parmi celles qui existent.

use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    keyboard::{self, Keyboard},
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{Phase, Touch},
};
use reseau::Trouble;

use crate::source::{Place, Source, ask};

/// Temps sans rien taper avant de chercher.
const PAUSE: Duration = Duration::from_millis(700);
/// Lettres acceptées.
const LIMIT: usize = 40;
/// Place et hauteur du nom tapé.
const FIELD: Rect = Rect::new(MARGIN, 8.0, ROOM, 56.0);
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Haut des réponses.
const TOP: f32 = FIELD.y + FIELD.h + 12.0;

/// Où en est la recherche.
enum State {
    /// Rien à chercher.
    Idle,
    Waiting(Receiver<Result<Vec<Place>, Trouble>>),
    Found(Vec<Place>),
    Failed,
}

pub struct Search {
    source: Source,
    name: String,
    state: State,
    /// Une recherche part à ce moment.
    due: Option<Instant>,
    keyboard: Keyboard,
    keyboard_changed: bool,
    scroll: Scroll,
    /// Là où les réponses se montrent, leur hauteur et leurs places.
    window: Rect,
    height: f32,
    rows: Vec<Rect>,
    shown: Option<(f32, Option<Point>)>,
}

impl Search {
    pub fn new(source: Source) -> Self {
        Self {
            source,
            name: String::new(),
            state: State::Idle,
            due: None,
            keyboard: Keyboard::prose(),
            keyboard_changed: false,
            scroll: Scroll::default(),
            window: Rect::default(),
            height: 0.0,
            rows: Vec::new(),
            shown: None,
        }
    }

    pub fn release(&mut self) {
        self.scroll.release();
        self.keyboard.release();
        self.keyboard_changed = true;
    }

    /// Renvoie la ville choisie.
    pub fn touch(&mut self, touch: Touch) -> Option<Place> {
        let below = touch.at.y >= self.window.y + self.window.h;
        if touch.phase != Phase::Down || !below {
            let point = self.scroll.touch(touch, self.window, self.height);
            if let Some(point) = point
                && let State::Found(places) = &self.state
            {
                let index = self.rows.iter().position(|row| row.contains(point))?;
                return places.get(index).cloned();
            }
        }
        // Le clavier oublie de lui-même un doigt qu'il n'a pas vu se poser.
        if touch.phase != Phase::Down || below {
            let keys = self.keyboard.handle(touch, self.window.y + self.window.h);
            self.keyboard_changed |= touch.phase != Phase::Move;
            self.type_keys(&keys);
        }
        None
    }

    fn type_keys(&mut self, keys: &[u8]) {
        for key in str::from_utf8(keys).unwrap_or_default().chars() {
            match key {
                '\x7f' => {
                    self.name.pop();
                }
                '\r' => {
                    self.search();
                    continue;
                }
                key if key.is_control() || self.name.chars().count() >= LIMIT => continue,
                key => self.name.push(key),
            }
            self.due = Some(Instant::now() + PAUSE);
            self.state = State::Idle;
            self.shown = None;
        }
    }

    fn search(&mut self) {
        self.due = None;
        self.shown = None;
        self.scroll = Scroll::default();
        let name = self.name.trim().to_owned();
        // Une seule lettre ne trouve rien.
        self.state = if name.chars().count() < 2 {
            State::Idle
        } else {
            let places = self.source.places;
            State::Waiting(ask(move || places(&name)))
        };
    }

    pub fn is_waiting(&self) -> bool {
        matches!(self.state, State::Waiting(_))
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.due.into_iter().chain(self.keyboard.deadline()).min()
    }

    pub fn tick(&mut self) {
        let keys = self.keyboard.tick();
        self.type_keys(&keys);
        if self.due.is_some_and(|when| when <= Instant::now()) {
            self.search();
        }
        let State::Waiting(answer) = &self.state else {
            return;
        };
        self.state = match answer.try_recv() {
            Ok(Ok(places)) => State::Found(places),
            Err(TryRecvError::Empty) => return,
            Ok(Err(trouble)) => {
                eprintln!("recherche : {trouble}");
                State::Failed
            }
            Err(TryRecvError::Disconnected) => State::Failed,
        };
        self.shown = None;
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let bottom = canvas.height() - keyboard::HEIGHT;
        self.window = Rect::new(0.0, TOP, WIDTH, bottom - TOP);
        let state = Some((self.scroll.offset(), self.scroll.held()));
        if full || self.shown != state {
            self.shown = state;
            canvas.fill(Rect::new(0.0, 0.0, WIDTH, bottom), theme::BACKGROUND);
            self.draw_field(canvas);
            canvas.clipped(TOP, bottom, |canvas| self.draw_answers(canvas));
        }
        if std::mem::take(&mut self.keyboard_changed) || full {
            self.keyboard.draw(canvas, bottom);
        }
    }

    fn draw_field(&self, canvas: &mut Canvas) {
        canvas.rounded(FIELD, theme::RADIUS, theme::SURFACE);
        let left = FIELD.x + MARGIN;
        let room = FIELD.w - 2.0 * MARGIN - 16.0;
        let (shown, color) = if self.name.is_empty() {
            ("Nom de la ville", theme::TEXT_SOFT)
        } else {
            (self.name.as_str(), theme::TEXT)
        };
        let style = canvas.fitted(text::LABEL, shown, room);
        let middle = FIELD.center().y;
        let width = canvas.text(at(left, middle - style.line / 2.0), style, color, shown);
        // La pastille sert de curseur.
        let x = if self.name.is_empty() { room } else { width };
        canvas.disc(at(left + x + 9.0, middle + 1.0), 5.0, theme::PATCH);
    }

    fn draw_answers(&mut self, canvas: &mut Canvas) {
        self.rows.clear();
        let soft = theme::TEXT_SOFT;
        let places = match &self.state {
            State::Found(places) if !places.is_empty() => places,
            other => {
                let words = match other {
                    State::Idle => {
                        "Seul ce nom est envoyé à Open-Meteo.com, pour trouver où est la ville."
                    }
                    State::Waiting(_) => "Recherche",
                    State::Found(_) => "Aucune ville de ce nom",
                    State::Failed => "Pas d'internet. Touche Entrée pour réessayer.",
                };
                canvas.paragraph(at(MARGIN, TOP), text::BODY, soft, words, ROOM);
                self.height = 0.0;
                return;
            }
        };
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        let (label, detail) = (canvas.line(text::LABEL), canvas.line(text::DETAIL));
        let row = (label + detail + 20.0).max(64.0);
        let all: f32 = places.iter().map(|_| row).sum();
        // Les places se comptent depuis le haut de l'écran, comme les touchers.
        let paper = Rect::new(MARGIN, TOP - offset, ROOM, all);
        canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        let mut y = TOP;
        for (index, found) in places.iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, row);
            let shown = Rect {
                y: y - offset,
                ..place
            };
            if index > 0 {
                canvas.fill(Rect { h: 1.0, ..shown }, theme::LINE);
            }
            let (mut ink, mut pale) = (theme::TEXT, soft);
            if held.is_some_and(|point| place.contains(point)) {
                canvas.rounded(shown, theme::RADIUS, theme::TEXT);
                (ink, pale) = (theme::BACKGROUND, theme::BACKGROUND);
            }
            let (x, room) = (2.0 * MARGIN, ROOM - 2.0 * MARGIN);
            let region = found.region();
            let name = canvas.fitted(text::LABEL, &found.name, room);
            let under = canvas.fitted(text::DETAIL, &region, room);
            let top = shown.y + (row - name.line - under.line) / 2.0;
            canvas.text(at(x, top), name, ink, &found.name);
            canvas.text(at(x, top + name.line), under, pale, &region);
            self.rows.push(place);
            y += row;
        }
        self.height = all + MARGIN;
    }
}

#[cfg(test)]
impl Search {
    /// Tape sur le clavier, sans viser les touches.
    pub fn type_for_test(&mut self, text: &str) {
        self.type_keys(text.as_bytes());
    }
}

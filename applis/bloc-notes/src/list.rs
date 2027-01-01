//! La liste des notes.

use std::time::SystemTime;

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    clock::Clock,
    icons, text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

use crate::store::{Note, seconds};

const TOP: f32 = 8.0;
/// Le doigt peut trembler d'autant sans faire défiler.
const SLACK: f32 = 8.0;

/// Ce que l'utilisateur a choisi.
#[derive(Debug)]
pub enum Choice {
    New,
    Open(String),
}

/// Doigt posé sur la liste.
#[derive(Clone, Copy, Debug)]
struct Drag {
    finger: usize,
    /// Hauteur du doigt et défilement au départ.
    start: f32,
    offset: f32,
    row: Option<usize>,
    moved: bool,
}

#[derive(Debug)]
pub struct List {
    notes: Vec<Note>,
    /// Défilement, en unités.
    offset: f32,
    /// Hauteur d'une note, connue au premier dessin.
    row: f32,
    drag: Option<Drag>,
    press: Press,
    button: Rect,
    changed: bool,
}

impl List {
    pub fn new(notes: Vec<Note>) -> Self {
        Self {
            notes,
            offset: 0.0,
            row: 64.0,
            drag: None,
            press: Press::default(),
            button: Rect::default(),
            changed: true,
        }
    }

    pub fn release(&mut self) {
        self.drag = None;
        self.press = Press::default();
    }

    /// Bas de la partie qui défile.
    fn bottom(&self) -> f32 {
        self.button.y - MARGIN
    }

    fn row_at(&self, y: f32) -> Option<usize> {
        let mut bottom = TOP - self.offset;
        self.notes.iter().position(|_| {
            bottom += self.row;
            (bottom - self.row..bottom).contains(&y)
        })
    }

    fn height(&self) -> f32 {
        self.notes.iter().map(|_| self.row).sum()
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        let pressed = self.press.current();
        let chosen = self.press.handle(touch, &[self.button]);
        self.changed |= pressed != self.press.current();
        if chosen.is_some() {
            return Some(Choice::New);
        }
        match (touch.phase, self.drag) {
            (Phase::Down, None) if touch.at.y < self.bottom() => {
                self.drag = Some(Drag {
                    finger: touch.finger,
                    start: touch.at.y,
                    offset: self.offset,
                    row: self.row_at(touch.at.y),
                    moved: false,
                });
                self.changed = true;
            }
            (Phase::Move, Some(mut drag)) if drag.finger == touch.finger => {
                let distance = touch.at.y - drag.start;
                drag.moved |= distance.abs() > SLACK;
                self.drag = Some(drag);
                if drag.moved {
                    let most = (self.height() + TOP - self.bottom()).max(0.0);
                    self.offset = (drag.offset - distance).clamp(0.0, most);
                    self.changed = true;
                }
            }
            (Phase::Up, Some(drag)) if drag.finger == touch.finger => {
                self.drag = None;
                self.changed = true;
                let row = drag.row.filter(|_| !drag.moved)?;
                return Some(Choice::Open(self.notes.get(row)?.name.clone()));
            }
            _ => {}
        }
        None
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        if !std::mem::take(&mut self.changed) && !full {
            return;
        }
        let place = canvas.height() - MARGIN - TOUCH;
        self.button = Rect::new(MARGIN, place, WIDTH - 2.0 * MARGIN, TOUCH);
        self.row = canvas.line(text::LABEL) + canvas.line(text::DETAIL) + 20.0;
        let bottom = self.bottom();
        canvas.clear(theme::BACKGROUND);
        if self.notes.is_empty() {
            let middle = bottom / 2.0;
            let title = at(MARGIN, middle - 32.0);
            canvas.text(title, text::TITLE, theme::TEXT, "Aucune note");
            let hint = "Touche « Nouvelle note » pour écrire.";
            let place = at(MARGIN, middle + 8.0);
            let room = WIDTH - 2.0 * MARGIN;
            canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, room);
        } else {
            canvas.clipped(TOP, bottom, |canvas| self.draw_rows(canvas));
        }
        let pressed = self.press.current().is_some();
        let icon = Some(icons::ADD);
        widgets::button(
            canvas,
            self.button,
            Kind::Main,
            icon,
            "Nouvelle note",
            pressed,
        );
    }

    fn draw_rows(&self, canvas: &mut Canvas) {
        let now = seconds(SystemTime::now());
        let top = TOP - self.offset;
        let paper = Rect::new(MARGIN, top, WIDTH - 2.0 * MARGIN, self.height());
        canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        let pressed = self
            .drag
            .filter(|drag| !drag.moved)
            .and_then(|drag| drag.row);
        let mut y = top;
        for (index, note) in self.notes.iter().enumerate() {
            let (ink, soft) = if pressed == Some(index) {
                let row = Rect::new(MARGIN, y, paper.w, self.row);
                canvas.rounded(row, theme::RADIUS, theme::TEXT);
                (theme::BACKGROUND, theme::BACKGROUND)
            } else {
                if index > 0 {
                    canvas.fill(Rect::new(MARGIN, y, paper.w, 1.0), theme::LINE);
                }
                (theme::TEXT, theme::TEXT_SOFT)
            };
            let title = shortened(canvas, &note.title, paper.w - 2.0 * MARGIN);
            canvas.text(at(2.0 * MARGIN, y + 10.0), text::LABEL, ink, &title);
            let date = Clock::relative(note.modified, now);
            canvas.text(
                at(2.0 * MARGIN, y + 10.0 + canvas.line(text::LABEL)),
                text::DETAIL,
                soft,
                &date,
            );
            y += self.row;
        }
    }
}

/// Coupe un titre trop long.
fn shortened(canvas: &mut Canvas, title: &str, width: f32) -> String {
    // Aucun titre de cette longueur ne tient : inutile de mesurer plus.
    let mut title: String = title.chars().take(80).collect();
    if canvas.measure(text::LABEL, &title) <= width {
        return title;
    }
    while title.pop().is_some() {
        let short = format!("{}...", title.trim_end());
        if canvas.measure(text::LABEL, &short) <= width {
            return short;
        }
    }
    title
}

//! Changer le nom d'un enregistrement.

use std::time::Instant;

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    keyboard::{self, Keyboard},
    text,
    theme::{self, MARGIN},
    widgets::Touch,
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const FIELD: Rect = Rect::new(MARGIN, 8.0, ROOM, 56.0);
/// Lettres d'un nom.
const MOST: usize = 60;

pub struct Naming {
    /// Le début de l'enregistrement à renommer.
    pub start: i64,
    text: String,
    /// Le nom qu'il aura sans nom choisi.
    date: String,
    keyboard: Keyboard,
    /// Haut du clavier.
    bottom: f32,
}

impl Naming {
    pub fn new(start: i64, name: Option<&str>, date: String) -> Self {
        Self {
            start,
            text: name.unwrap_or_default().to_owned(),
            date,
            keyboard: Keyboard::prose(),
            bottom: f32::MAX,
        }
    }

    pub fn release(&mut self) {
        self.keyboard.release();
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.keyboard.deadline()
    }

    /// Renvoie le nom quand Entrée est touchée, avec une majuscule.
    pub fn touch(&mut self, touch: Touch) -> Option<String> {
        let keys = self.keyboard.handle(touch, self.bottom);
        self.type_keys(&keys)
    }

    pub fn tick(&mut self) {
        // Seul l'effacement se répète, jamais Entrée.
        let keys = self.keyboard.tick();
        self.type_keys(&keys);
    }

    fn type_keys(&mut self, keys: &[u8]) -> Option<String> {
        for key in str::from_utf8(keys).unwrap_or_default().chars() {
            match key {
                '\x7f' => {
                    self.text.pop();
                }
                '\r' => return Some(capitalized(self.text.trim())),
                key if key.is_control() => {}
                key if self.text.chars().count() < MOST => self.text.push(key),
                _ => {}
            }
        }
        None
    }

    pub fn draw(&mut self, canvas: &mut Canvas) {
        self.bottom = canvas.height() - keyboard::HEIGHT;
        canvas.clear(theme::BACKGROUND);
        canvas.rounded(FIELD, theme::RADIUS, theme::SURFACE);
        let (left, room) = (FIELD.x + MARGIN, FIELD.w - 2.0 * MARGIN - 18.0);
        let style = canvas.sized(text::LABEL);
        let top = FIELD.center().y - style.line / 2.0;
        let mut cursor = at(left + 5.0, FIELD.center().y + 1.0);
        if self.text.is_empty() {
            let hint = canvas.shortened(style, &self.date, room);
            canvas.text(at(left + 18.0, top), style, theme::TEXT_SOFT, &hint);
        } else {
            // D'un long nom, c'est la fin qu'on est en train d'écrire.
            let mut shown = self.text.as_str();
            while canvas.measure(style, shown) > room {
                let mut letters = shown.chars();
                letters.next();
                shown = letters.as_str();
            }
            cursor.x += 4.0 + canvas.text(at(left, top), style, theme::TEXT, shown);
        }
        canvas.disc(cursor, 5.0, theme::PATCH);
        let help = "Entrée garde ce nom. Sans nom, l'enregistrement porte sa date.";
        let place = at(MARGIN, FIELD.y + FIELD.h + 12.0);
        canvas.paragraph(place, text::DETAIL, theme::TEXT_SOFT, help, ROOM);
        self.keyboard.draw(canvas, self.bottom);
    }
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

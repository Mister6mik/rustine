//! Écrire le nom d'une liste ou d'une ligne.

use std::time::Instant;

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    keyboard::{self, Keyboard},
    text,
    theme::{self, MARGIN},
    widgets::{Phase, Touch},
};

use crate::store::MOST_ITEMS;

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const FIELD: Rect = Rect::new(MARGIN, 8.0, ROOM, 56.0);

/// À quoi sert ce qu'on écrit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Le nom d'une nouvelle liste.
    NewList,
    /// Un autre nom pour la liste ouverte.
    RenameList,
    /// Des lignes, l'une après l'autre.
    Add,
    /// Un autre nom pour cette ligne.
    Rename(usize),
}

impl Purpose {
    pub fn title(self) -> &'static str {
        match self {
            Self::NewList => "Nouvelle liste",
            Self::RenameList | Self::Rename(_) => "Renommer",
            Self::Add => "Ajouter",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::NewList => "Courses, valise, à lire",
            Self::RenameList => "Nom de la liste",
            Self::Add | Self::Rename(_) => "Quoi ?",
        }
    }

    /// Lettres acceptées. Le nom d'une liste tient dans l'en-tête.
    fn limit(self) -> usize {
        match self {
            Self::NewList | Self::RenameList => 24,
            Self::Add | Self::Rename(_) => 80,
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::NewList => "Entrée crée la liste, et tu peux la remplir aussitôt.",
            Self::Add => "Entrée ajoute la ligne, et tu peux taper la suivante.",
            Self::RenameList | Self::Rename(_) => "Entrée garde ce nom.",
        }
    }
}

pub struct Writer {
    pub purpose: Purpose,
    text: String,
    /// La liste est pleine : rien ne s'ajoute plus.
    full: bool,
    keyboard: Keyboard,
    /// Haut du clavier.
    bottom: f32,
    /// Ce qui est à redessiner.
    changed: bool,
    keyboard_changed: bool,
}

impl Writer {
    pub fn new(purpose: Purpose, text: &str) -> Self {
        Self {
            purpose,
            text: text.to_owned(),
            full: false,
            keyboard: Keyboard::prose(),
            bottom: f32::MAX,
            changed: true,
            keyboard_changed: true,
        }
    }

    /// La liste est pleine : rend le mot qui n'a pas pu être ajouté.
    pub fn refuse(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.full = true;
        self.changed = true;
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn release(&mut self) {
        self.keyboard.release();
        self.keyboard_changed = true;
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.keyboard.deadline()
    }

    /// Renvoie ce qui a été écrit quand Entrée est touchée, avec une majuscule.
    pub fn touch(&mut self, touch: Touch) -> Option<String> {
        let keys = self.keyboard.handle(touch, self.bottom);
        self.keyboard_changed |= touch.phase != Phase::Move;
        self.type_keys(&keys)
    }

    pub fn tick(&mut self) {
        // Seules les flèches et l'effacement se répètent, jamais Entrée.
        let keys = self.keyboard.tick();
        self.type_keys(&keys);
    }

    fn type_keys(&mut self, keys: &[u8]) -> Option<String> {
        for key in str::from_utf8(keys).unwrap_or_default().chars() {
            self.changed = true;
            match key {
                '\x7f' => {
                    self.text.pop();
                }
                '\r' => {
                    let text = std::mem::take(&mut self.text);
                    return Some(capitalized(text.trim()));
                }
                key if key.is_control() => {}
                key if self.text.chars().count() < self.purpose.limit() => self.text.push(key),
                _ => {}
            }
        }
        None
    }

    /// `written` : les lignes déjà dans la liste, de la plus ancienne à la plus récente.
    pub fn draw<'a>(
        &mut self,
        canvas: &mut Canvas,
        written: impl DoubleEndedIterator<Item = &'a str>,
        full: bool,
    ) {
        self.bottom = canvas.height() - keyboard::HEIGHT;
        let (changed, keys) = (self.changed, self.keyboard_changed);
        (self.changed, self.keyboard_changed) = (false, false);
        if changed || full {
            let bottom = self.bottom;
            canvas.fill(Rect::new(0.0, 0.0, WIDTH, bottom), theme::BACKGROUND);
            self.draw_field(canvas);
            canvas.clipped(0.0, bottom, |canvas| {
                let mut y = FIELD.y + FIELD.h + 12.0;
                let (color, help) = if self.full {
                    let words = format!("La liste est pleine : {MOST_ITEMS} lignes au plus.");
                    (theme::DANGER, words)
                } else {
                    (theme::TEXT_SOFT, self.purpose.help().to_owned())
                };
                y += canvas.paragraph(at(MARGIN, y), text::DETAIL, color, &help, ROOM);
                y += 12.0;
                let style = canvas.sized(text::BODY);
                for name in written.rev() {
                    if y > bottom {
                        break;
                    }
                    let name = canvas.shortened(style, name, ROOM - 20.0);
                    canvas.disc(at(MARGIN + 5.0, y + style.line / 2.0), 4.0, theme::LINE);
                    canvas.text(at(MARGIN + 20.0, y), style, theme::TEXT, &name);
                    y += style.line + 8.0;
                }
            });
        }
        if keys || full {
            self.keyboard.draw(canvas, self.bottom);
        }
    }

    fn draw_field(&self, canvas: &mut Canvas) {
        canvas.rounded(FIELD, theme::RADIUS, theme::SURFACE);
        let (left, room) = (FIELD.x + MARGIN, FIELD.w - 2.0 * MARGIN - 16.0);
        let style = canvas.sized(text::LABEL);
        let top = FIELD.center().y - style.line / 2.0;
        let cursor = at(left + 5.0, FIELD.center().y + 1.0);
        if self.text.is_empty() {
            canvas.disc(cursor, 5.0, theme::PATCH);
            let hint = canvas.shortened(style, self.purpose.hint(), room);
            canvas.text(at(left + 18.0, top), style, theme::TEXT_SOFT, &hint);
            return;
        }
        // D'un long texte, c'est la fin qu'on est en train d'écrire.
        let mut shown = self.text.as_str();
        while canvas.measure(style, shown) > room {
            let mut letters = shown.chars();
            letters.next();
            shown = letters.as_str();
        }
        let width = canvas.text(at(left, top), style, theme::TEXT, shown);
        canvas.disc(at(cursor.x + width + 4.0, cursor.y), 5.0, theme::PATCH);
    }
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_clean_names() {
        let mut writer = Writer::new(Purpose::NewList, "");
        assert_eq!(writer.type_keys("  éclairs ".as_bytes()), None);
        assert_eq!(writer.type_keys(b"\r").as_deref(), Some("Éclairs"));
        assert_eq!(writer.type_keys(b"\r").as_deref(), Some(""));
        let long = "é".repeat(200);
        writer.type_keys(long.as_bytes());
        assert_eq!(writer.text.chars().count(), 24);
        writer.type_keys(b"\x7f");
        assert_eq!(writer.text.chars().count(), 23);
    }
}

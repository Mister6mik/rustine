//! Ajouter une appli par son adresse.

use std::time::Instant;

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons,
    keyboard::{self, Keyboard},
    protocol::LONGEST_ORIGIN,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};
use paquet::host;

use crate::poster::{ROOM, draw_problem};

const FIELD: f32 = 54.0;
/// Côté de la croix qui vide le champ.
const CROSS: f32 = 20.0;

pub struct Address {
    typed: String,
    pub problem: Option<String>,
    keyboard: Keyboard,
    keyboard_changed: bool,
    press: Press,
    /// Le bouton, puis la croix.
    places: [Rect; 2],
    top: f32,
    shown: Option<(String, Option<usize>)>,
}

/// L'adresse à demander, ou pourquoi elle est refusée.
pub fn complete(typed: &str) -> Result<String, &'static str> {
    const WRONG: &str = "Cette adresse est incomplète ou mal écrite.";
    let typed = typed.trim();
    let scheme = typed
        .split_once("://")
        .map(|(scheme, _)| scheme.to_lowercase());
    let address = match scheme.as_deref() {
        None => format!("https://{typed}"),
        Some("https") => format!("https{}", typed.get(5..).unwrap_or_default()),
        Some("http") => {
            return Err(
                "Une adresse en http n'est pas protégée : n'importe qui peut changer \
                        l'appli en route. Il en faut une en https.",
            );
        }
        Some(_) => return Err(WRONG),
    };
    let dotted = host(&address).ok_or(WRONG)?.contains('.');
    let address = raw(&address).unwrap_or(address);
    if !dotted || address.len() > LONGEST_ORIGIN {
        return Err(WRONG);
    }
    Ok(address)
}

/// La page d'un fichier sur GitHub n'est pas le fichier : voici où il est.
fn raw(address: &str) -> Option<String> {
    let path = address.strip_prefix("https://github.com/")?;
    let (repository, file) = path.split_once("/blob/")?;
    (repository.split('/').count() == 2)
        .then(|| format!("https://raw.githubusercontent.com/{repository}/{file}"))
}

impl Address {
    pub fn new(typed: String, problem: Option<String>) -> Self {
        Self {
            typed,
            problem,
            keyboard: Keyboard::address(),
            keyboard_changed: false,
            press: Press::default(),
            places: [Rect::default(); 2],
            top: 0.0,
            shown: None,
        }
    }

    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn release(&mut self) {
        self.press = Press::default();
        self.keyboard.release();
        self.keyboard_changed = true;
    }

    /// Vrai s'il faut chercher l'adresse tapée.
    pub fn touch(&mut self, touch: Touch) -> bool {
        let below = touch.at.y >= self.top;
        if touch.phase != Phase::Down || !below {
            match self.press.handle(touch, &self.places) {
                Some(0) => return !self.typed.is_empty(),
                Some(_) => {
                    self.typed.clear();
                    self.problem = None;
                    self.shown = None;
                }
                None => {}
            }
        }
        if touch.phase != Phase::Down || below {
            let keys = self.keyboard.handle(touch, self.top);
            self.keyboard_changed |= touch.phase != Phase::Move;
            return self.type_keys(&keys);
        }
        false
    }

    pub fn type_keys(&mut self, keys: &[u8]) -> bool {
        for key in str::from_utf8(keys).unwrap_or_default().chars() {
            match key {
                '\x7f' => drop(self.typed.pop()),
                '\r' => return !self.typed.is_empty(),
                key if !key.is_ascii_graphic() || self.typed.len() >= LONGEST_ORIGIN => continue,
                key => self.typed.push(key),
            }
            self.problem = None;
            self.shown = None;
        }
        false
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.keyboard.deadline()
    }

    pub fn tick(&mut self) {
        let keys = self.keyboard.tick();
        self.type_keys(&keys);
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        self.top = canvas.height() - keyboard::HEIGHT;
        let state = Some((self.typed.clone(), self.press.current()));
        if full || self.shown != state {
            self.shown = state;
            canvas.fill(Rect::new(0.0, 0.0, WIDTH, self.top), theme::BACKGROUND);
            self.draw_form(canvas);
        }
        if std::mem::take(&mut self.keyboard_changed) || full {
            self.keyboard.draw(canvas, self.top);
        }
    }

    fn draw_form(&mut self, canvas: &mut Canvas) {
        let label = canvas.sized(text::LABEL);
        canvas.text(at(MARGIN, 8.0), label, theme::TEXT, "Adresse de l'appli");
        let field = Rect::new(MARGIN, 8.0 + label.line + 10.0, ROOM, FIELD);
        let border = if self.problem.is_some() {
            theme::DANGER
        } else {
            theme::OUTLINE
        };
        canvas.rounded(field, theme::RADIUS, border);
        canvas.rounded(field.inset(2.0), theme::RADIUS - 2.0, theme::SURFACE);

        // La fin se voit toujours : c'est elle qu'on tape.
        let style = text::TERMINAL.exactly(16.0 / 14.0);
        let (left, middle) = (field.x + 18.0, field.center().y);
        let room = field.w - 18.0 - 12.0 - TOUCH;
        let mut shown = self.typed.as_str();
        while canvas.measure(style, shown) > room {
            let mut letters = shown.chars();
            letters.next();
            shown = letters.as_str();
        }
        let width = canvas.text(
            at(left, middle - style.line / 2.0),
            style,
            theme::TEXT,
            shown,
        );
        let x = left + width + 5.0;
        canvas.fill(Rect::new(x - 1.0, middle - 11.0, 2.0, 23.0), theme::PATCH);
        canvas.disc(at(x, middle - 11.0), 5.0, theme::PATCH);

        let cross = Rect::new(field.x + field.w - TOUCH - 3.0, field.y + 3.0, TOUCH, TOUCH);
        let empty = self.typed.is_empty();
        if !empty {
            let corner = at(cross.center().x - CROSS / 2.0, middle - CROSS / 2.0);
            icons::draw(canvas, &icons::CLOSE, corner, CROSS, theme::TEXT);
        }
        let y = field.y + field.h + 12.0;
        if let Some(problem) = &self.problem {
            draw_problem(canvas, y, problem);
        } else {
            let hint = "Elle se termine souvent par .rustine.";
            canvas.paragraph(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, hint, ROOM);
        }
        let place = Rect::new(MARGIN, self.top - MARGIN - TOUCH, ROOM, TOUCH);
        let words = if self.problem.is_some() {
            "Réessayer"
        } else {
            "Chercher"
        };
        let kind = if empty { Kind::Disabled } else { Kind::Main };
        let held = self.press.current() == Some(0) && !empty;
        widgets::button(canvas, place, kind, None, words, held);
        self.places = [place, if empty { Rect::default() } else { cross }];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_completed_or_refused() {
        for (typed, address) in [
            ("example.org/demineur", "https://example.org/demineur"),
            (" HTTPS://example.org/a ", "https://example.org/a"),
            (
                "github.com/moi/jeu/blob/main/jeu.rustine",
                "https://raw.githubusercontent.com/moi/jeu/main/jeu.rustine",
            ),
            (
                "github.com/moi/jeu/releases/a.rustine",
                "https://github.com/moi/jeu/releases/a.rustine",
            ),
        ] {
            assert_eq!(complete(typed).as_deref(), Ok(address));
        }
        for bad in [
            "",
            "localhost",
            "ftp://example.org",
            "a b.org",
            "moi@example.org",
        ] {
            assert!(complete(bad).is_err(), "{bad}");
        }
        assert!(complete("http://example.org").is_err_and(|why| why.contains("https")));
    }

    #[test]
    fn a_github_page_counts_with_the_address_of_its_file() {
        let page = |length: usize| {
            let start = "https://github.com/a/b/blob/";
            format!("{start}{}", "c".repeat(length - start.len()))
        };
        assert_eq!(
            complete(&page(LONGEST_ORIGIN - 10)).map(|address| address.len()),
            Ok(LONGEST_ORIGIN)
        );
        assert!(complete(&page(LONGEST_ORIGIN - 9)).is_err());
    }
}

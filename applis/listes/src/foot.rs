//! Le bas d'un écran : un ou deux boutons, et parfois une phrase avec son action.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::Icon,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

const GAP: f32 = 12.0;

/// Ce qui a été touché.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// L'action de la phrase.
    Notice,
    /// Un bouton, compté depuis la gauche.
    Button(usize),
}

/// Un bouton à dessiner.
pub type Label = (Kind, Option<Icon>, &'static str);

/// Une phrase, et le nom de son action.
pub type Notice<'a> = Option<(&'a str, &'static str)>;

#[derive(Default)]
pub struct Foot {
    press: Press,
    /// La place de l'action de la phrase, puis celles des boutons. Sans phrase, la première est
    /// vide.
    places: Vec<Rect>,
}

impl Foot {
    pub fn pressed(&self) -> Option<usize> {
        self.press.current()
    }

    pub fn release(&mut self) {
        self.press = Press::default();
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Hit> {
        let place = self.press.handle(touch, &self.places)?;
        Some(place.checked_sub(1).map_or(Hit::Notice, Hit::Button))
    }

    /// Dessine, et renvoie le bas de ce qui peut défiler au-dessus.
    pub fn draw(&mut self, canvas: &mut Canvas, buttons: &[Label], notice: Notice<'_>) -> f32 {
        let top = canvas.height() - MARGIN - TOUCH;
        let room = WIDTH - 2.0 * MARGIN;
        let places = match buttons.len() {
            2 => widgets::pair(top).to_vec(),
            _ => vec![Rect::new(MARGIN, top, room, TOUCH)],
        };
        let pressed = self.press.current();
        for (index, ((kind, icon, label), place)) in buttons.iter().zip(&places).enumerate() {
            let pressed = pressed == Some(index + 1);
            widgets::button(canvas, *place, *kind, icon.clone(), label, pressed);
        }
        self.places = vec![Rect::default()];
        let mut bottom = top - GAP;
        if let Some((words, action)) = notice {
            let band = Rect::new(MARGIN, top - GAP - TOUCH, room, TOUCH);
            canvas.rounded(band, theme::RADIUS, theme::SURFACE_HIGH);
            let strong = canvas.fitted(text::BODY_STRONG, action, 120.0);
            let wide = canvas.measure(strong, action) + 2.0 * MARGIN;
            let place = Rect::new(band.x + band.w - wide, band.y, wide, band.h);
            let ink = if pressed == Some(0) {
                canvas.rounded(place, theme::RADIUS, theme::TEXT);
                theme::BACKGROUND
            } else {
                theme::TEXT
            };
            canvas.centered(place, strong, ink, action);
            let plain = canvas.sized(text::BODY);
            let words = canvas.shortened(plain, words, band.w - wide - MARGIN);
            let line = at(band.x + MARGIN, band.center().y - plain.line / 2.0);
            canvas.text(line, plain, theme::TEXT, &words);
            self.places = vec![place];
            bottom = band.y - GAP;
        }
        self.places.extend(places);
        bottom
    }
}

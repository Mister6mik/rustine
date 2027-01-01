//! Dessin au doigt : chaque doigt laisse un trait de sa couleur.

use crate::{
    app::{App, TOP},
    input::FINGERS,
    phone::Phone,
};
use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons::{self, Icon},
    text,
    theme::{self, MARGIN, Rgb},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

/// Largeur du trait.
const BRUSH: f32 = 18.0;
const COLORS: [Rgb; 5] = [
    theme::PATCH,
    theme::VALVE,
    theme::GLUE,
    theme::DANGER,
    theme::TEXT,
];
/// Traits gardés pour redessiner la page. Au-delà, les plus anciens sont oubliés.
const CAPACITY: usize = 20_000;

struct Stroke {
    from: Point,
    to: Point,
    color: Rgb,
}

/// La page et les doigts posés.
#[derive(Default)]
pub struct Drawing {
    strokes: Vec<Stroke>,
    /// Nombre de traits déjà à l'écran.
    drawn: usize,
    last: [Option<Point>; FINGERS],
    press: Press,
    button_changed: bool,
    redraw: bool,
    /// Place du bouton, connue au premier dessin.
    button: Rect,
}

impl App for Drawing {
    fn name(&self) -> &'static str {
        "Dessin"
    }

    fn icon(&self) -> Icon {
        icons::DRAWING
    }

    fn close(&mut self) {
        self.last = [None; FINGERS];
        self.press = Press::default();
    }

    fn touch(&mut self, touch: Touch, _phone: &mut Phone) {
        let pressed = self.press.current();
        if self.press.handle(touch, &[self.button]).is_some() {
            self.strokes.clear();
            self.redraw = true;
        }
        self.button_changed |= pressed != self.press.current();

        let Some(last) = self.last.get_mut(touch.finger) else {
            return;
        };
        let from = match touch.phase {
            Phase::Down if touch.at.y >= self.button.y - MARGIN => return,
            Phase::Down => touch.at,
            Phase::Move => match *last {
                Some(from) => from,
                None => return,
            },
            Phase::Up => {
                *last = None;
                return;
            }
        };
        *last = Some(touch.at);
        if self.strokes.len() >= CAPACITY {
            self.strokes.drain(..CAPACITY / 2);
            self.redraw = true;
        }
        // Le premier trait remplace la consigne.
        self.redraw |= self.strokes.is_empty();
        let color = COLORS.get(touch.finger % COLORS.len());
        self.strokes.push(Stroke {
            from,
            to: touch.at,
            color: color.copied().unwrap_or(theme::TEXT),
        });
    }

    fn draw(&mut self, canvas: &mut Canvas, _phone: &Phone, full: bool) {
        let bottom = canvas.height() - 2.0 * MARGIN - TOUCH;
        self.button = Rect::new(MARGIN, bottom + MARGIN, WIDTH - 2.0 * MARGIN, TOUCH);
        if full || std::mem::take(&mut self.redraw) {
            self.drawn = 0;
            canvas.fill(Rect::new(0.0, TOP, WIDTH, bottom - TOP), theme::BACKGROUND);
            if self.strokes.is_empty() {
                canvas.text(
                    at(MARGIN, TOP + 8.0),
                    text::BODY,
                    theme::TEXT_SOFT,
                    "Dessine avec un ou deux doigts.",
                );
            }
        }
        canvas.clipped(TOP, bottom, |canvas| {
            for stroke in self.strokes.iter().skip(self.drawn) {
                canvas.stroke(&[stroke.from, stroke.to], BRUSH, stroke.color);
            }
        });
        self.drawn = self.strokes.len();
        if full || std::mem::take(&mut self.button_changed) {
            let pressed = self.press.current().is_some();
            widgets::button(
                canvas,
                self.button,
                Kind::Secondary,
                Some(icons::ERASE),
                "Effacer",
                pressed,
            );
        }
    }
}

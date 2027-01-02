//! Clavier de chiffres, pour taper un code.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons,
    text::{self, Face, Style},
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, Touch},
};

use crate::{
    code::{LONGEST, SHORTEST},
    input::FINGERS,
};

/// Taille d'une touche, et espace entre deux.
const KEY: (f32, f32) = (104.0, 64.0);
const GAP: f32 = 8.0;
/// Hauteur des points qui remplacent les chiffres tapés.
const DOTS: f32 = 72.0;
/// Chiffre d'une touche.
const FIGURE: Style = Style {
    face: Face::SemiBold,
    size: 28.0,
    line: 32.0,
    spacing: 0.0,
    most: 1.0,
};

/// Hauteur du bouton sous les touches, et espace au-dessus.
const BUTTON: (f32, f32) = (48.0, 12.0);

/// Ce qu'on a fait du clavier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Code(String),
    /// Le bouton sous les touches.
    Later,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Digit(char),
    Erase,
    Done,
}

const KEYS: [Key; 12] = [
    Key::Digit('1'),
    Key::Digit('2'),
    Key::Digit('3'),
    Key::Digit('4'),
    Key::Digit('5'),
    Key::Digit('6'),
    Key::Digit('7'),
    Key::Digit('8'),
    Key::Digit('9'),
    Key::Erase,
    Key::Digit('0'),
    Key::Done,
];

/// Une question, le code tapé, et les touches.
#[derive(Debug, Default)]
pub struct Keypad {
    title: String,
    /// Sous le titre : une précision, ou ce qui n'allait pas.
    detail: String,
    /// La précision dit ce qui n'allait pas.
    wrong: bool,
    /// Essais qui restent, et combien il y en avait.
    left: Option<(u8, u8)>,
    /// Longueurs permises.
    lengths: (usize, usize),
    /// Bouton sous les touches.
    button: Option<&'static str>,
    /// Les touches ne répondent plus.
    frozen: bool,
    digits: String,
    places: Vec<Rect>,
    fingers: [Press; FINGERS],
    changed: bool,
}

impl Keypad {
    pub fn new(title: &str, detail: &str) -> Self {
        Self {
            title: title.to_owned(),
            detail: detail.to_owned(),
            lengths: (SHORTEST, LONGEST),
            changed: true,
            ..Self::default()
        }
    }

    /// Pour un code de cette longueur, au moins et au plus.
    pub fn lengths(mut self, least: usize, most: usize) -> Self {
        self.lengths = (least, most);
        self
    }

    /// Ajoute un bouton sous les touches.
    pub fn button(mut self, label: &'static str) -> Self {
        self.button = Some(label);
        self
    }

    /// Dit si la précision est une erreur, et combien d'essais il reste.
    pub fn warn(&mut self, wrong: bool, left: Option<(u8, u8)>) {
        if (self.wrong, self.left) != (wrong, left) {
            (self.wrong, self.left) = (wrong, left);
            self.changed = true;
        }
    }

    /// Change la précision, et fige ou non les touches.
    pub fn explain(&mut self, detail: String, frozen: bool) {
        if (&self.detail, self.frozen) != (&detail, frozen) {
            (self.detail, self.frozen) = (detail, frozen);
            self.changed = true;
        }
    }

    /// Oublie les doigts posés.
    pub fn release(&mut self) {
        self.fingers = Default::default();
    }

    /// Renvoie le code quand il est validé. Il est alors oublié ici.
    pub fn touch(&mut self, touch: Touch) -> Option<String> {
        match self.press(touch)? {
            Typed::Code(code) => Some(code),
            Typed::Later => None,
        }
    }

    /// Comme [`Keypad::touch`], avec le bouton sous les touches.
    pub fn press(&mut self, touch: Touch) -> Option<Typed> {
        self.changed = true;
        let press = self.fingers.get_mut(touch.finger)?;
        let chosen = press.handle(touch, &self.places)?;
        if chosen == KEYS.len() {
            return Some(Typed::Later);
        }
        if self.frozen {
            return None;
        }
        match KEYS.get(chosen)? {
            Key::Digit(digit) if self.digits.len() < self.lengths.1 => self.digits.push(*digit),
            Key::Erase => {
                self.digits.pop();
            }
            Key::Done if self.is_enough() => {
                return Some(Typed::Code(std::mem::take(&mut self.digits)));
            }
            Key::Digit(_) | Key::Done => {}
        }
        None
    }

    fn is_enough(&self) -> bool {
        self.digits.len() >= self.lengths.0
    }

    pub fn draw(&mut self, canvas: &mut Canvas, top: f32, full: bool) {
        if !std::mem::take(&mut self.changed) && !full {
            return;
        }
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, top, WIDTH, height - top), theme::BACKGROUND);
        let room = WIDTH - 2.0 * MARGIN;
        let mut y = top + 16.0;
        let title = at(MARGIN, y);
        y += canvas.paragraph(title, text::TITLE, theme::TEXT, &self.title, room) + 8.0;
        let (color, indent) = if self.wrong {
            let middle = y + canvas.line(text::BODY) / 2.0;
            icons::draw(
                canvas,
                &icons::ALERT,
                at(MARGIN - 4.0, middle - 10.0),
                20.0,
                theme::DANGER,
            );
            (theme::DANGER, 20.0)
        } else {
            (theme::TEXT_SOFT, 0.0)
        };
        let detail = at(MARGIN + indent, y);
        y += canvas.paragraph(detail, text::BODY, color, &self.detail, room - indent) + 12.0;
        self.draw_tries(canvas, y);

        let below = self.button.map_or(0.0, |_| BUTTON.0 + BUTTON.1);
        let keys = height - MARGIN - below - 4.0 * KEY.1 - 3.0 * GAP;
        self.draw_dots(canvas, keys - DOTS / 2.0 - 8.0);
        self.places.clear();
        let (mut x, mut y) = (MARGIN, keys);
        for (index, key) in KEYS.into_iter().enumerate() {
            let place = Rect::new(x, y, KEY.0, KEY.1);
            self.places.push(place);
            let pressed = self.fingers.iter().any(|f| f.current() == Some(index));
            self.draw_key(canvas, key, place, pressed);
            x += KEY.0 + GAP;
            if index % 3 == 2 {
                (x, y) = (MARGIN, y + KEY.1 + GAP);
            }
        }
        if let Some(label) = self.button {
            let place = Rect::new(MARGIN, height - MARGIN - BUTTON.0, room, BUTTON.0);
            let pressed = self.fingers.iter().any(|f| f.current() == Some(KEYS.len()));
            self.places.push(place);
            widgets::button(canvas, place, Kind::Secondary, None, label, pressed);
        }
    }

    /// Un point par essai, plein s'il reste.
    fn draw_tries(&self, canvas: &mut Canvas, y: f32) {
        let Some((left, most)) = self.left else {
            return;
        };
        let middle = y + canvas.line(text::BODY) / 2.0;
        let mut x = MARGIN + 5.0;
        for index in 0..most {
            if index < left {
                canvas.disc(at(x, middle), 5.0, theme::TEXT);
            } else {
                canvas.disc(at(x, middle), 5.0, theme::OUTLINE);
                canvas.disc(at(x, middle), 3.5, theme::BACKGROUND);
            }
            x += 16.0;
        }
        let words = match left {
            0 | 1 => format!("{left} essai"),
            _ => format!("{left} essais"),
        };
        canvas.text(at(x, y), text::BODY, theme::TEXT_SOFT, &words);
    }

    /// Un point par chiffre tapé, et un rond vide pour chacun des premiers.
    fn draw_dots(&self, canvas: &mut Canvas, y: f32) {
        let count = self.digits.len().max(self.lengths.0);
        let step = 32.0;
        let mut x = WIDTH / 2.0 - step / 2.0;
        for _ in 1..count {
            x -= step / 2.0;
        }
        for index in 0..count {
            let center = at(x + step / 2.0, y);
            if index < self.digits.len() {
                canvas.disc(center, 8.0, theme::TEXT);
            } else {
                canvas.disc(center, 8.0, theme::OUTLINE);
                canvas.disc(center, 6.0, theme::BACKGROUND);
            }
            x += step;
        }
    }

    fn draw_key(&self, canvas: &mut Canvas, key: Key, place: Rect, pressed: bool) {
        let ready = key != Key::Done || self.is_enough();
        let (paper, ink) = match key {
            _ if self.frozen || !ready => (theme::SURFACE_HIGH, theme::TEXT_SOFT),
            _ if pressed => (theme::TEXT, theme::BACKGROUND),
            Key::Done => (theme::PATCH, theme::ON_PATCH),
            Key::Erase => (theme::SURFACE_HIGH, theme::TEXT),
            Key::Digit(_) => (theme::SURFACE, theme::TEXT),
        };
        canvas.rounded(place, theme::RADIUS, paper);
        let mut buffer = [0; 4];
        match key {
            Key::Digit(digit) => {
                canvas.centered(place, FIGURE, ink, digit.encode_utf8(&mut buffer));
            }
            Key::Erase => {
                let center = place.center();
                let corner = at(center.x - 14.0, center.y - 14.0);
                icons::draw(canvas, &icons::ERASE, corner, 28.0, ink);
            }
            Key::Done => {
                let style = canvas.fitted(text::LABEL, "Valider", place.w - 16.0);
                canvas.centered(place, style, ink, "Valider");
            }
        }
    }
}

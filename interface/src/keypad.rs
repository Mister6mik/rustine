//! Clavier de chiffres, pour taper un code.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons,
    text::{self, Face, Style},
    theme::{self, MARGIN},
    widgets::{Phase, Press, Touch},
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
            changed: true,
            ..Self::default()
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
        if self.frozen && touch.phase == Phase::Down {
            return None;
        }
        self.changed = true;
        let press = self.fingers.get_mut(touch.finger)?;
        let chosen = press.handle(touch, &self.places)?;
        match KEYS.get(chosen)? {
            Key::Digit(digit) if self.digits.len() < LONGEST => self.digits.push(*digit),
            Key::Erase => {
                self.digits.pop();
            }
            Key::Done if self.is_enough() => return Some(std::mem::take(&mut self.digits)),
            Key::Digit(_) | Key::Done => {}
        }
        None
    }

    fn is_enough(&self) -> bool {
        self.digits.len() >= SHORTEST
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
        let detail = at(MARGIN, y);
        canvas.paragraph(detail, text::BODY, theme::TEXT_SOFT, &self.detail, room);

        let keys = height - MARGIN - 4.0 * KEY.1 - 3.0 * GAP;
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
    }

    /// Un point par chiffre tapé, et un rond vide pour chacun des quatre premiers.
    fn draw_dots(&self, canvas: &mut Canvas, y: f32) {
        let count = self.digits.len().max(SHORTEST);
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

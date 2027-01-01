//! Un bandeau posé sur l'écran : une alerte sous l'en-tête, ou un conseil plus bas.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

const SIDE: f32 = 8.0;
/// Distance à glisser vers le haut pour le fermer.
const SWIPE: f32 = 24.0;

/// Ce qui précède le texte.
#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    Alert(Icon),
    /// La pastille qui glisse vers la droite.
    Slide,
}

/// Ce que montre le bandeau.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub picture: Picture,
    pub title: String,
    pub detail: String,
    /// Bouton, s'il y a quelque chose à faire.
    pub button: Option<&'static str>,
}

/// Bord du bandeau qui est fixé.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    Top(f32),
    Bottom(f32),
}

/// Réponse de l'utilisateur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Close,
    Act,
}

/// Le bandeau affiché.
#[derive(Debug, Default)]
pub struct Banner {
    shown: Option<(Content, Option<usize>)>,
    press: Press,
    start: Option<(usize, f32)>,
    /// Tout le bandeau, puis la croix et le bouton.
    rect: Rect,
    places: Vec<Rect>,
}

impl Banner {
    /// Zone occupée, une fois dessiné.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Reply> {
        let chosen = self.press.handle(touch, &self.places);
        match (touch.phase, self.start) {
            (Phase::Down, None) => self.start = Some((touch.finger, touch.at.y)),
            (Phase::Up, Some((finger, start))) if finger == touch.finger => {
                self.start = None;
                if start - touch.at.y >= SWIPE {
                    return Some(Reply::Close);
                }
            }
            _ => {}
        }
        chosen.map(|index| match index {
            0 => Reply::Close,
            _ => Reply::Act,
        })
    }

    /// Dessine s'il a changé, ou si `full`.
    pub fn draw(&mut self, canvas: &mut Canvas, content: &Content, anchor: Anchor, full: bool) {
        let wanted = (content.clone(), self.press.current());
        if !full && self.shown.as_ref() == Some(&wanted) {
            return;
        }
        let wide = WIDTH - 2.0 * SIDE;
        let lead = match content.picture {
            Picture::Alert(_) => 24.0,
            Picture::Slide => 48.0,
        };
        let left = SIDE + MARGIN + lead + 12.0;
        let room = WIDTH - SIDE - 8.0 - TOUCH - 8.0 - left;
        let (line, small) = (canvas.line(text::LABEL), canvas.line(text::DETAIL));
        let title = canvas.wrap(text::LABEL, &content.title, room);
        let detail = canvas.wrap(text::DETAIL, &content.detail, room);
        let lines = title.iter().map(|_| line);
        let words: f32 = lines.chain(detail.iter().map(|_| small)).sum();
        let head = words.max(TOUCH);
        let under = content.button.map_or(0.0, |_| 8.0 + TOUCH);
        let height = 8.0 + head + under + 12.0;
        let top = match anchor {
            Anchor::Top(top) => top,
            Anchor::Bottom(bottom) => bottom - height,
        };
        self.rect = Rect::new(SIDE, top, wide, height);
        canvas.rounded(self.rect, theme::RADIUS, theme::OUTLINE);
        canvas.rounded(self.rect.inset(2.0), theme::RADIUS - 2.0, theme::SURFACE);

        let middle = top + 8.0 + head / 2.0;
        let corner = at(SIDE + MARGIN, middle - 12.0);
        match &content.picture {
            Picture::Alert(icon) => icons::draw(canvas, icon, corner, 24.0, theme::GLUE),
            Picture::Slide => {
                let tip = at(corner.x + 44.0, middle);
                for from in [
                    at(corner.x + 12.0, middle),
                    at(tip.x - 7.0, middle - 7.0),
                    at(tip.x - 7.0, middle + 7.0),
                ] {
                    canvas.stroke(&[from, tip], 2.0, theme::TEXT);
                }
                canvas.disc(at(corner.x + 8.0, middle), 8.0, theme::PATCH);
            }
        }
        let mut y = middle - words / 2.0;
        for words in &title {
            canvas.text(at(left, y), text::LABEL, theme::TEXT, words);
            y += line;
        }
        for words in &detail {
            canvas.text(at(left, y), text::DETAIL, theme::TEXT_SOFT, words);
            y += small;
        }

        let pressed = self.press.current();
        let cross = Rect::new(
            WIDTH - SIDE - 8.0 - TOUCH,
            middle - TOUCH / 2.0,
            TOUCH,
            TOUCH,
        );
        self.places = vec![cross];
        let ink = if pressed == Some(0) {
            canvas.rounded(cross, theme::RADIUS, theme::TEXT);
            theme::BACKGROUND
        } else {
            theme::TEXT
        };
        let place = at(cross.x + 12.0, cross.y + 12.0);
        icons::draw(canvas, &icons::CLOSE, place, 24.0, ink);
        if let Some(label) = content.button {
            let x = SIDE + MARGIN;
            let button = Rect::new(x, top + 16.0 + head, wide - MARGIN - 16.0, TOUCH);
            self.places.push(button);
            let pressed = pressed == Some(1);
            // Le bouton est posé sur un panneau, pas sur le fond.
            widgets::button(canvas, button, Kind::Secondary, None, label, pressed);
        }
        self.shown = Some(wanted);
    }
}

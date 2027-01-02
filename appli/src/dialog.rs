//! Question posée en bas de l'écran.

use crate::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::Icon,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

/// Espace entre le haut du dialogue et la question, puis entre le texte et les boutons.
const SPACE: f32 = 24.0;
/// Espace entre deux boutons empilés.
const GAP: f32 = 12.0;

/// Une réponse possible.
#[derive(Clone, Debug)]
pub struct Answer {
    label: &'static str,
    icon: Option<Icon>,
    kind: Kind,
}

impl Answer {
    /// Réponse courante.
    #[must_use]
    pub const fn new(label: &'static str) -> Self {
        Self {
            label,
            icon: None,
            kind: Kind::Secondary,
        }
    }

    /// La même, avec cet aspect.
    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// La même, précédée d'une icône.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Une question et ses réponses.
#[derive(Debug)]
pub struct Dialog {
    question: String,
    detail: String,
    answers: Vec<Answer>,
    press: Press,
    /// Bouton affiché pressé.
    shown: Option<usize>,
    /// Places des boutons, connues au premier dessin.
    places: Vec<Rect>,
}

impl Dialog {
    /// Prépare une question. Deux réponses se placent côte à côte, le refus à gauche. Davantage
    /// s'empilent : le refus va alors en dernier, près du pouce.
    #[must_use]
    pub fn new(question: &str, detail: &str, answers: impl Into<Vec<Answer>>) -> Self {
        Self {
            question: question.to_owned(),
            detail: detail.to_owned(),
            answers: answers.into(),
            press: Press::default(),
            shown: None,
            places: Vec::new(),
        }
    }

    /// Traite un toucher. Renvoie le numéro de la réponse choisie.
    pub fn touch(&mut self, touch: Touch) -> Option<usize> {
        self.press.handle(touch, &self.places)
    }

    fn rows(&self) -> usize {
        match self.answers.len() {
            count @ ..=2 => count.min(1),
            count => count,
        }
    }

    /// Hauteur du dialogue, qui dépend de la taille du texte.
    pub fn height(&self, canvas: &mut Canvas) -> f32 {
        let room = WIDTH - 2.0 * MARGIN;
        let question = lines(canvas, text::TITLE, &self.question, room);
        let detail = lines(canvas, text::BODY, &self.detail, room);
        let buttons: f32 = (0..self.rows()).map(|_| TOUCH + GAP).sum();
        SPACE + question + 8.0 + detail + SPACE + buttons - GAP + MARGIN
    }

    /// Dessine le dialogue la première fois, s'il a changé, ou si `full`.
    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let pressed = self.press.current();
        let drawn = !self.places.is_empty();
        if !full && drawn && self.shown == pressed {
            return;
        }
        let bottom = canvas.height();
        let height = self.height(canvas);
        let top = bottom - height;
        canvas.fill(Rect::new(0.0, top, WIDTH, height), theme::BACKGROUND);
        canvas.fill(Rect::new(0.0, top, WIDTH, 2.0), theme::OUTLINE);
        let room = WIDTH - 2.0 * MARGIN;
        let mut y = top + SPACE;
        let question = at(MARGIN, y);
        y += 8.0 + canvas.paragraph(question, text::TITLE, theme::TEXT, &self.question, room);
        let detail = at(MARGIN, y);
        y += SPACE + canvas.paragraph(detail, text::BODY, theme::TEXT_SOFT, &self.detail, room);
        self.places = if self.answers.len() == 2 {
            widgets::pair(y).to_vec()
        } else {
            let mut next = y;
            let stacked = self.answers.iter().map(|_| {
                let place = Rect::new(MARGIN, next, room, TOUCH);
                next += TOUCH + GAP;
                place
            });
            stacked.collect()
        };
        for (index, (place, answer)) in self.places.iter().zip(&self.answers).enumerate() {
            let (icon, pressed) = (answer.icon.clone(), pressed == Some(index));
            widgets::button(canvas, *place, answer.kind, icon, answer.label, pressed);
        }
        self.shown = pressed;
    }
}

fn lines(canvas: &mut Canvas, style: text::Style, text: &str, room: f32) -> f32 {
    let line = canvas.line(style);
    canvas.wrap(style, text, room).iter().map(|_| line).sum()
}

//! Question posée en bas de l'écran.

use crate::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    text,
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

/// Espace entre le haut du dialogue et la question, puis entre le texte et les boutons.
const SPACE: f32 = 24.0;
/// Espace entre deux boutons empilés.
const GAP: f32 = 12.0;

/// Côté de l'image d'une question, et espace avant le titre.
const PICTURE: f32 = 52.0;
const BESIDE: f32 = 14.0;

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

/// L'icône de ce dont parle la question, posée sur sa couleur.
#[derive(Clone, Debug)]
pub struct Picture {
    /// L'icône.
    pub icon: Icon,
    /// Son fond.
    pub paper: Color,
    /// Sa couleur.
    pub ink: Color,
    /// Vrai pour la pastille : c'est ouvert.
    pub dot: bool,
}

/// Une question et ses réponses.
#[derive(Debug)]
pub struct Dialog {
    question: String,
    detail: String,
    picture: Option<Picture>,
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
            picture: None,
            answers: answers.into(),
            press: Press::default(),
            shown: None,
            places: Vec::new(),
        }
    }

    /// La même, avec une image devant la question.
    #[must_use]
    pub fn picture(mut self, picture: Picture) -> Self {
        self.picture = Some(picture);
        self
    }

    /// Début, largeur et hauteur de la question.
    fn title(&self, canvas: &mut Canvas) -> (f32, f32, f32) {
        let (left, least) = match self.picture {
            Some(_) => (MARGIN + PICTURE + BESIDE, PICTURE),
            None => (MARGIN, 0.0),
        };
        let room = WIDTH - MARGIN - left;
        let height = lines(canvas, text::TITLE, &self.question, room);
        (left, room, height.max(least))
    }

    /// Traite un toucher. Renvoie le numéro de la réponse choisie.
    pub fn touch(&mut self, touch: Touch) -> Option<usize> {
        self.press.handle(touch, &self.places)
    }

    /// Hauteur du détail, avec l'espace qui le sépare de la question. Rien s'il est vide.
    fn detail(&self, canvas: &mut Canvas) -> f32 {
        if self.detail.is_empty() {
            return 0.0;
        }
        let room = WIDTH - 2.0 * MARGIN;
        8.0 + lines(canvas, text::BODY, &self.detail, room)
    }

    fn rows(&self) -> usize {
        match self.answers.len() {
            count @ ..=2 => count.min(1),
            count => count,
        }
    }

    /// Hauteur du dialogue, qui dépend de la taille du texte.
    pub fn height(&self, canvas: &mut Canvas) -> f32 {
        let (_, _, question) = self.title(canvas);
        let buttons: f32 = (0..self.rows()).map(|_| TOUCH + GAP).sum();
        SPACE + question + self.detail(canvas) + SPACE + buttons - GAP + MARGIN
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
        let (left, wide, tall) = self.title(canvas);
        if let Some(picture) = &self.picture {
            let place = Rect::new(MARGIN, y + (tall - PICTURE) / 2.0, PICTURE, PICTURE);
            canvas.rounded(place, theme::RADIUS, picture.paper);
            let corner = at(place.x + 12.0, place.y + 12.0);
            icons::draw(canvas, &picture.icon, corner, PICTURE - 24.0, picture.ink);
            if picture.dot {
                let corner = at(place.x + place.w, place.y);
                canvas.disc(corner, 9.0, theme::BACKGROUND);
                canvas.disc(corner, 5.0, theme::PATCH);
            }
        }
        let words = lines(canvas, text::TITLE, &self.question, wide);
        let question = at(left, y + (tall - words) / 2.0);
        canvas.paragraph(question, text::TITLE, theme::TEXT, &self.question, wide);
        let detail = at(MARGIN, y + tall + 8.0);
        canvas.paragraph(detail, text::BODY, theme::TEXT_SOFT, &self.detail, room);
        y += tall + self.detail(canvas) + SPACE;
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

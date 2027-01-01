//! Demande de confirmation, en bas de l'écran.

use crate::{
    canvas::{Canvas, Rect, WIDTH, at},
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

/// Hauteur d'un dialogue.
pub const HEIGHT: f32 = 178.0;

/// Une question et ses deux réponses.
#[derive(Debug)]
pub struct Dialog {
    question: String,
    detail: String,
    /// Noms des deux boutons : refuser, puis confirmer.
    answers: [&'static str; 2],
    /// Aspect du bouton qui confirme.
    kind: Kind,
    press: Press,
    /// Bouton affiché pressé.
    shown: Option<usize>,
    /// Places des boutons, connues au premier dessin.
    places: [Rect; 2],
}

impl Dialog {
    /// Prépare une question.
    #[must_use]
    pub fn new(question: &str, detail: &str, answers: [&'static str; 2], kind: Kind) -> Self {
        Self {
            question: question.to_owned(),
            detail: detail.to_owned(),
            answers,
            kind,
            press: Press::default(),
            shown: None,
            places: [Rect::default(); 2],
        }
    }

    /// Traite un toucher. Renvoie vrai si l'utilisateur confirme, faux s'il refuse.
    pub fn touch(&mut self, touch: Touch) -> Option<bool> {
        Some(self.press.handle(touch, &self.places)? == 1)
    }

    /// Dessine le dialogue s'il a changé, ou si `full`.
    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let pressed = self.press.current();
        if !full && self.shown == pressed {
            return;
        }
        let bottom = canvas.height();
        let top = bottom - HEIGHT;
        canvas.fill(Rect::new(0.0, top, WIDTH, HEIGHT), theme::BACKGROUND);
        canvas.fill(Rect::new(0.0, top, WIDTH, 2.0), theme::OUTLINE);
        let question = at(MARGIN, top + 26.0);
        canvas.text(question, text::TITLE, theme::TEXT, &self.question);
        let detail = at(MARGIN, top + 66.0);
        canvas.text(detail, text::BODY, theme::TEXT_SOFT, &self.detail);
        self.places = widgets::pair(bottom - MARGIN - TOUCH);
        let [cancel, confirm] = self.places;
        let [no, yes] = self.answers;
        let is = |index| pressed == Some(index);
        widgets::button(canvas, cancel, Kind::Secondary, None, no, is(0));
        widgets::button(canvas, confirm, self.kind, None, yes, is(1));
        self.shown = pressed;
    }
}

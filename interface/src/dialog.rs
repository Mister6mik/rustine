//! Demande de confirmation, en bas de l'écran.

use crate::{
    canvas::{Canvas, Rect, WIDTH, at},
    phone::Stop,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

const HEIGHT: f32 = 178.0;

/// La réponse à un dialogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Cancel,
    Confirm(Stop),
}

/// Confirmation d'un arrêt.
#[derive(Debug)]
pub struct Dialog {
    stop: Stop,
    press: Press,
    /// Bouton affiché pressé.
    shown: Option<usize>,
    /// Places d'« Annuler » et de l'action, connues au premier dessin.
    places: [Rect; 2],
}

impl Dialog {
    pub fn new(stop: Stop) -> Self {
        Self {
            stop,
            press: Press::default(),
            shown: None,
            places: [Rect::default(); 2],
        }
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Answer> {
        let chosen = self.press.handle(touch, &self.places)?;
        Some(if chosen == 0 {
            Answer::Cancel
        } else {
            Answer::Confirm(self.stop)
        })
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let pressed = self.press.current();
        if !full && self.shown == pressed {
            return;
        }
        let closing = "Les programmes ouverts seront fermés.";
        let (question, consequence, verb) = match self.stop {
            Stop::PowerOff => ("Éteindre le téléphone ?", closing, "Éteindre"),
            Stop::Reboot => ("Redémarrer ?", closing, "Redémarrer"),
            Stop::Fastboot => (
                "Passer en fastboot ?",
                "L'ordinateur pourra installer une version.",
                "Passer",
            ),
        };
        let bottom = canvas.height();
        let top = bottom - HEIGHT;
        canvas.fill(Rect::new(0.0, top, WIDTH, HEIGHT), theme::BACKGROUND);
        canvas.fill(Rect::new(0.0, top, WIDTH, 2.0), theme::OUTLINE);
        canvas.text(at(MARGIN, top + 26.0), text::TITLE, theme::TEXT, question);
        canvas.text(
            at(MARGIN, top + 66.0),
            text::BODY,
            theme::TEXT_SOFT,
            consequence,
        );
        let width = (WIDTH - 2.0 * MARGIN - 12.0) / 2.0;
        self.places = [MARGIN, MARGIN + width + 12.0]
            .map(|x| Rect::new(x, bottom - MARGIN - TOUCH, width, TOUCH));
        let [cancel, confirm] = self.places;
        let is = |index| pressed == Some(index);
        widgets::button(canvas, cancel, Kind::Secondary, None, "Annuler", is(0));
        widgets::button(canvas, confirm, Kind::Main, None, verb, is(1));
        self.shown = pressed;
    }
}

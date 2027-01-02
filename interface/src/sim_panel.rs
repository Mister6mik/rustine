//! Taper le code de la carte SIM, ou la débloquer.
//!
//! Un code n'est jamais essayé deux fois tout seul : la carte se bloque après trois erreurs. Il
//! n'est gardé nulle part.

use appli::{
    canvas::Canvas,
    icons, theme,
    widgets::{Kind, Touch},
};
use commun::modem::{Card, Check, Code, Order, State};

use crate::{
    app::TOP,
    keypad::{Keypad, Typed},
    page::{Button, Hit, Item, Page},
};

/// Essais d'une carte neuve, pour son code PIN et pour son code PUK.
const TRIES: (u8, u8) = (3, 10);
const LATER: &str = "Plus tard";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Later,
    Unblock,
}

/// Où on en est.
#[derive(Debug)]
enum Step {
    Pin(Keypad),
    /// La carte est bloquée : ce que c'est, et quoi faire.
    Blocked,
    Puk(Keypad),
    /// Le nouveau code PIN, puis encore une fois. Ce qui est déjà tapé est gardé.
    New(Code, Keypad),
    Again(Code, String, Keypad),
}

/// L'écran.
#[derive(Debug)]
pub struct SimPanel {
    step: Step,
    page: Page<Action>,
    /// Un code vient de partir, et la carte n'a pas encore répondu.
    sent: bool,
    redraw: bool,
}

fn pin() -> Keypad {
    Keypad::new("Code de la SIM", "Tape le code PIN de ta carte.").button(LATER)
}

fn puk() -> Keypad {
    Keypad::new("Code PUK", "8 chiffres, donnés par ton opérateur.")
        .lengths(8, 8)
        .button(LATER)
}

fn new(detail: &str) -> Keypad {
    Keypad::new("Nouveau code PIN", detail).button(LATER)
}

impl Default for SimPanel {
    fn default() -> Self {
        Self {
            step: Step::Pin(pin()),
            page: Page::default(),
            sent: false,
            redraw: true,
        }
    }
}

/// Vrai si la carte attend un code.
pub fn is_wanted(state: Option<&State>) -> bool {
    state.is_some_and(|state| matches!(state.card, Card::Pin | Card::Puk))
}

impl SimPanel {
    pub fn release(&mut self) {
        self.page.release();
        if let Some(keypad) = self.keypad() {
            keypad.release();
        }
    }

    fn keypad(&mut self) -> Option<&mut Keypad> {
        match &mut self.step {
            Step::Blocked => None,
            Step::Pin(keypad)
            | Step::Puk(keypad)
            | Step::New(_, keypad)
            | Step::Again(_, _, keypad) => Some(keypad),
        }
    }

    fn go(&mut self, step: Step) {
        self.step = step;
        self.redraw = true;
    }

    fn send(&mut self, order: &Order) {
        // Un service absent se voit déjà à son état.
        self.sent = order.send().is_ok();
    }

    /// Renvoie vrai s'il faut quitter l'écran.
    pub fn touch(&mut self, touch: Touch) -> bool {
        let Some(keypad) = self.keypad() else {
            match self.page.touch(touch) {
                Some(Hit::Chosen(Action::Later)) => return true,
                Some(Hit::Chosen(Action::Unblock)) => self.go(Step::Puk(puk())),
                _ => {}
            }
            return false;
        };
        let digits = match keypad.press(touch) {
            Some(Typed::Later) => return true,
            Some(Typed::Code(digits)) => digits,
            None => return false,
        };
        match std::mem::replace(&mut self.step, Step::Blocked) {
            Step::Pin(keypad) => {
                self.send(&Order::Pin(Code(digits)));
                self.step = Step::Pin(keypad);
            }
            Step::Blocked => {}
            Step::Puk(_) => self.go(Step::New(Code(digits), new("De 4 à 8 chiffres."))),
            Step::New(puk, _) => {
                self.go(Step::Again(
                    puk,
                    digits,
                    new("Encore une fois, pour être sûr."),
                ));
            }
            Step::Again(code, first, _) if first == digits => {
                self.send(&Order::Puk(code, Code(digits)));
                self.go(Step::Puk(puk()));
            }
            Step::Again(puk, ..) => {
                let detail = "Les deux codes étaient différents. Recommence.";
                self.go(Step::New(puk, new(detail)));
            }
        }
        false
    }

    /// Suit ce que dit la carte.
    fn follow(&mut self, state: &State) {
        match (state.card, &self.step) {
            (Card::Puk, Step::Pin(_)) => self.go(Step::Blocked),
            (Card::Pin, Step::Pin(_)) | (Card::Puk, _) => {}
            _ => self.go(Step::Pin(pin())),
        }
        // L'état a bougé : la réponse est arrivée, ou elle est en chemin.
        self.sent &= state.check == Check::None;
        let waiting = self.sent || state.check == Check::Running;
        let wrong = !waiting && state.check == Check::Refused;
        let (most, usual) = match &self.step {
            Step::Pin(_) => (TRIES.0, "Tape le code PIN de ta carte."),
            _ => (TRIES.1, "8 chiffres, donnés par ton opérateur."),
        };
        if let Step::Pin(keypad) | Step::Puk(keypad) = &mut self.step {
            let detail = match (waiting, wrong) {
                (true, _) => "La carte vérifie le code.",
                (_, true) => "Ce n'est pas le bon code.",
                _ => usual,
            };
            keypad.explain(detail.to_owned(), waiting);
            keypad.warn(wrong, state.tries.map(|left| (left, most.max(left))));
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas, state: &State, full: bool) {
        self.follow(state);
        let full = std::mem::take(&mut self.redraw) || full;
        if let Some(keypad) = self.keypad() {
            keypad.draw(canvas, TOP, full);
        } else {
            self.page.set(blocked());
            self.page.draw(canvas, (TOP, canvas.height()), full);
        }
    }
}

fn blocked() -> Vec<Item<Action>> {
    let button = |label, action| Button {
        label,
        icon: None,
        kind: Kind::Secondary,
        action,
    };
    let soft = "Après dix erreurs, la carte ne servira plus jamais. Le reste du téléphone marche \
                toujours.";
    vec![
        Item::Title("Carte SIM bloquée".to_owned()),
        Item::Notice(
            icons::SIM,
            "Trois codes faux".to_owned(),
            "Il faut le code PUK, à 8 chiffres, donné par ton opérateur.".to_owned(),
        ),
        Item::Text(soft.to_owned(), theme::TEXT_SOFT),
        Item::Buttons(vec![
            button(LATER, Action::Later),
            button("Taper le PUK", Action::Unblock),
        ]),
    ]
}

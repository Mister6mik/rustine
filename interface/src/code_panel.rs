//! Écran des réglages pour choisir, changer ou retirer le code de verrouillage.

use std::time::Instant;

use appli::{
    canvas::Canvas,
    protocol::Header,
    theme,
    widgets::{Kind, Touch},
};

use crate::{
    app::TOP,
    code::{Code, FILE, SHORTEST},
    keypad::Keypad,
    page::{Button, Hit, Item, Page},
    phone::Phone,
};

/// Ce que fait un appui.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Choose,
    Remove,
}

/// Ce qu'on est en train de taper.
#[derive(Debug)]
enum Step {
    /// Le code actuel, avant de le changer ou de le retirer.
    Current(Action),
    New,
    /// Le nouveau, une seconde fois. Il est gardé pour comparer.
    Again(String),
}

/// L'écran.
#[derive(Default)]
pub struct CodePanel {
    page: Page<Action>,
    step: Option<(Step, Keypad)>,
    /// Une écriture a échoué.
    problem: Option<String>,
    redraw: bool,
}

impl CodePanel {
    pub fn header() -> Header {
        Header {
            back: true,
            ..Header::new("Code")
        }
    }

    /// Renvoie vrai s'il reste quelque chose à montrer.
    pub fn back(&mut self) -> bool {
        self.redraw = true;
        self.step.take().is_some()
    }

    pub fn release(&mut self) {
        self.page.release();
        if let Some((_, keypad)) = &mut self.step {
            keypad.release();
        }
    }

    fn ask(&mut self, step: Step, detail: &str) {
        let title = match step {
            Step::Current(_) => "Ton code actuel",
            Step::New => "Ton nouveau code",
            Step::Again(_) => "Encore une fois",
        };
        self.step = Some((step, Keypad::new(title, detail)));
        self.redraw = true;
    }

    fn ask_new(&mut self, detail: &str) {
        self.ask(Step::New, detail);
    }

    pub fn touch(&mut self, touch: Touch, phone: &mut Phone) {
        let Some((_, keypad)) = &mut self.step else {
            let Some(Hit::Chosen(action)) = self.page.touch(touch) else {
                return;
            };
            if phone.code().is_some() {
                self.ask(Step::Current(action), "");
            } else {
                self.ask_new(HINT);
            }
            return;
        };
        let Some(digits) = keypad.touch(touch) else {
            return;
        };
        match self.step.take() {
            Some((Step::Current(action), keypad)) => {
                if !phone.try_code(&digits) {
                    self.step = Some((Step::Current(action), keypad));
                } else if action == Action::Remove {
                    self.finish(phone, None);
                } else {
                    self.ask_new(HINT);
                }
            }
            Some((Step::New, _)) => self.ask(Step::Again(digits), "Pour être sûr."),
            Some((Step::Again(first), _)) if first == digits => match Code::new(&digits) {
                Ok(code) => self.finish(phone, Some(code)),
                Err(e) => self.problem = Some(e.to_string()),
            },
            Some((Step::Again(_), _)) => {
                self.ask_new("Les deux codes étaient différents. Recommence.");
            }
            None => {}
        }
    }

    fn finish(&mut self, phone: &mut Phone, code: Option<Code>) {
        self.problem = phone.set_code(code).err().map(|e| e.to_string());
        self.redraw = true;
    }

    pub fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool) {
        let full = std::mem::take(&mut self.redraw) || full;
        if let Some((step, keypad)) = &mut self.step {
            if matches!(step, Step::Current(_)) {
                let now = Instant::now();
                let tries = phone.tries();
                keypad.explain(tries.words(now), tries.wait(now).is_some());
            }
            keypad.draw(canvas, TOP, full);
            return;
        }
        let problem = self.problem.as_ref();
        self.page.set(items(phone.code().is_some(), problem));
        self.page.draw(canvas, (TOP, canvas.height()), full);
    }
}

const HINT: &str = "De 4 à 8 chiffres.";
const _: () = assert!(SHORTEST == 4 && crate::code::LONGEST == 8);

fn items(set: bool, problem: Option<&String>) -> Vec<Item<Action>> {
    let button = |label, kind, action| Button {
        label,
        icon: None,
        kind,
        action,
    };
    let (title, buttons) = if set {
        let remove = button("Retirer", Kind::Secondary, Action::Remove);
        let change = button("Changer", Kind::Secondary, Action::Choose);
        ("Ton téléphone demande un code", vec![remove, change])
    } else {
        let choose = button("Choisir un code", Kind::Main, Action::Choose);
        ("Ton téléphone s'ouvre sans code", vec![choose])
    };
    let soft = |text: &str| Item::Text(text.to_owned(), theme::TEXT_SOFT);
    let mut items = vec![Item::Title(title.to_owned())];
    if let Some(problem) = problem {
        let text = format!("Ton choix n'a pas pu être gardé : {problem}");
        items.push(Item::Text(text, theme::GLUE));
    }
    items.push(soft(
        "Le code empêche d'ouvrir le téléphone depuis son écran. Il ne protège pas d'un \
         ordinateur branché en USB, qui peut toujours lire tes données.",
    ));
    let forgotten = format!("Code oublié : depuis l'ordinateur, efface {FILE}.");
    items.push(soft(&forgotten));
    items.push(Item::Buttons(buttons));
    items
}

//! La copie des contacts de la carte SIM dans le carnet.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use appli::{dialog::Answer, dialog::Dialog, icons, widgets::Kind};
use commun::{
    contacts::{self, Contact, MOST, MOST_NUMBERS, next_color, sorted},
    messages::read_copy,
};

/// La puce peut être en train d'envoyer un message.
const PATIENCE: Duration = Duration::from_secs(90);

/// Une copie demandée au système.
pub struct Copy {
    id: u32,
    end: Instant,
}

/// Où elle en est.
#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Failed,
    Done(Vec<Contact>),
}

impl Copy {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            end: Instant::now() + PATIENCE,
        }
    }

    /// Regarde si le système a répondu.
    pub fn check(&self, path: &Path) -> Progress {
        match read_copy(path, self.id) {
            Some(Some(text)) => Progress::Done(contacts::parse(&text)),
            Some(None) => Progress::Failed,
            None if Instant::now() > self.end => Progress::Failed,
            None => Progress::Waiting,
        }
    }
}

/// Le carnet avec ceux de la carte, et combien de numéros sont nouveaux. Ce qui y est déjà ne
/// change pas.
pub fn merged(book: &[Contact], card: Vec<Contact>) -> (Vec<Contact>, usize) {
    let mut book = book.to_vec();
    let mut added = 0;
    for person in card {
        let name = sorted(&person.name);
        for number in person.numbers {
            let fits = |known: &&mut Contact| {
                sorted(&known.name) == name && known.numbers.len() < MOST_NUMBERS
            };
            if contacts::of(&book, &number).is_some() {
                continue;
            }
            if let Some(known) = book.iter_mut().find(fits) {
                known.numbers.push(number);
            } else if book.len() < MOST {
                let color = next_color(&book);
                book.push(Contact {
                    name: person.name.clone(),
                    color,
                    numbers: vec![number],
                });
            } else {
                return (book, added);
            }
            added += 1;
        }
    }
    (book, added)
}

pub fn question() -> Dialog {
    let answers = [
        Answer::new("Annuler"),
        Answer::new("Copier").kind(Kind::Main).icon(icons::PERSON),
    ];
    Dialog::new(
        "Copier les contacts de la carte SIM ?",
        "Ils s'ajouteront à ton carnet. La carte ne change pas.",
        answers,
    )
}

pub fn told(title: &str, detail: &str) -> Dialog {
    Dialog::new(title, detail, [Answer::new("Compris").kind(Kind::Main)])
}

pub fn result(found: usize, added: usize) -> Dialog {
    match (found, added) {
        (0, _) => told("Aucun contact sur la carte", "Ton carnet n'a pas changé."),
        (_, 0) => told("Rien de nouveau", "Ton carnet a déjà tous ces numéros."),
        (_, 1) => told("Un numéro copié", "Il est dans ton carnet."),
        (_, added) => told(
            &format!("{added} numéros copiés"),
            "Ils sont dans ton carnet.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_adds_without_changing_or_repeating() {
        let book = contacts::parse("# 2 Zoé\n0639980110\n");
        let card = "# 0 zoe\n+33639980110\n0639980111\n# 0 Lou\n0639980112\n+33639980112\n";
        let (book, added) = merged(&book, contacts::parse(card));
        assert_eq!(added, 2);
        let text = contacts::to_text(&book);
        assert_eq!(
            text,
            "# 2 Zoé\n0639980110\n0639980111\n# 0 Lou\n0639980112\n"
        );
        let again = contacts::parse(&text);
        assert_eq!(merged(&again, again.clone()).1, 0);
    }
}

//! Le carnet : la liste, une personne, et de quoi la changer.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons, text,
    theme::{self, MARGIN},
    widgets::{self, Kind, TOUCH},
};
use commun::{
    contacts::{Contact, MOST_NUMBERS, sorted},
    messages::{dialled, national, readable},
};

use crate::{
    Action, Focus,
    pad::Pad,
    paint::{PAPERS, ROOM, field, paper, poster, row, tile},
};

const FIELD: f32 = 48.0;
const ROW: f32 = 60.0;

/// Les personnes dont le nom ou un numéro contient ces lettres.
pub fn matching(contacts: &[Contact], wanted: &str) -> Vec<usize> {
    let name = sorted(wanted.trim());
    let digits: String = wanted.chars().filter(char::is_ascii_digit).collect();
    let fits = |contact: &Contact| {
        let words = sorted(&contact.name);
        let named =
            words.split(' ').any(|word| word.starts_with(&name)) || words.starts_with(&name);
        let mut numbers = contact.numbers.iter().map(|number| national(number));
        named || digits.len() > 1 && numbers.any(|number| number.contains(&digits))
    };
    let found = contacts
        .iter()
        .enumerate()
        .filter(|(_, contact)| fits(contact));
    found.map(|(index, _)| index).collect()
}

/// La liste, par ordre alphabétique, sous le champ de recherche.
pub fn list(
    canvas: &mut Canvas,
    pad: &mut Pad<Action>,
    contacts: &[Contact],
    (search, active): (&str, bool),
    bottom: f32,
) {
    let found = matching(contacts, search);
    let small = canvas.line(text::DETAIL);
    let high = ROW.max(canvas.line(text::BODY_STRONG) + 24.0);
    let group = |index: usize| {
        let name = contacts.get(index).map(|contact| sorted(&contact.name));
        name.and_then(|name| name.chars().next())
            .filter(|c| c.is_alphabetic())
    };
    // Une première passe mesure la page.
    let (mut y, mut before) = (0.0, None);
    let mut places = Vec::new();
    for index in found {
        let letter = Some(group(index));
        let first = before != letter;
        if first {
            y += if before.is_some() { 12.0 } else { 4.0 };
            places.push((y, None, letter.flatten()));
            y += small + 6.0;
        }
        places.push((y, Some(index), letter.flatten()));
        y += high;
        before = letter;
    }
    let top = 8.0 + FIELD + 8.0;
    let window = Rect::new(0.0, top, WIDTH, bottom - top);
    let offset = pad.open(window, y + 12.0);
    canvas.clipped(top, bottom, |canvas| {
        canvas.fill(window, theme::BACKGROUND);
        let starts = |at: usize| places.get(at).is_none_or(|(_, index, _)| index.is_none());
        for (at_row, (y, index, letter)) in places.iter().enumerate() {
            let y = top + y - offset;
            if y > bottom || y + high < top {
                continue;
            }
            let Some((index, contact)) = index.and_then(|i| Some((i, contacts.get(i)?))) else {
                let letter = letter.map_or("#".to_owned(), |c| c.to_uppercase().to_string());
                canvas.text(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, &letter);
                continue;
            };
            let place = Rect::new(MARGIN, y, ROOM, high);
            let zone = Rect::new(MARGIN, y + offset, ROOM, high);
            let pressed = pad.add(zone, Action::Person(index));
            let first = starts(at_row.wrapping_sub(1));
            row(canvas, place, first, starts(at_row + 1), pressed);
            let middle = place.center().y;
            tile(
                canvas,
                Rect::new(MARGIN + 14.0, middle - 20.0, 40.0, 40.0),
                Some(contact),
            );
            let style = canvas.sized(text::BODY_STRONG);
            let name = canvas.shortened(style, &contact.name, ROOM - 84.0);
            canvas.text(
                at(MARGIN + 70.0, middle - style.line / 2.0),
                style,
                theme::TEXT,
                &name,
            );
        }
        if places.is_empty() {
            let words = "Personne ne porte ce nom.";
            canvas.paragraph(
                at(MARGIN, top + 8.0),
                text::BODY,
                theme::TEXT_SOFT,
                words,
                ROOM,
            );
        }
    });
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, top), theme::BACKGROUND);
    let place = Rect::new(MARGIN, 8.0, ROOM, FIELD);
    pad.fix(place, Action::Focus(Focus::Search));
    field(canvas, place, search, "Chercher un nom", active);
}

/// Une personne : son affiche, et ses numéros.
pub fn person(canvas: &mut Canvas, pad: &mut Pad<Action>, contact: &Contact) {
    canvas.clear(theme::BACKGROUND);
    let high = 200.0;
    poster(
        canvas,
        Rect::new(MARGIN, 8.0, ROOM, high),
        &contact.name,
        contact.color,
    );
    let mut y = high + 24.0;
    let count = contact.numbers.len();
    let strong = canvas.sized(text::BODY_STRONG);
    let small = canvas.sized(text::DETAIL);
    let tall = (strong.line + small.line + 16.0).max(ROW);
    for (index, number) in contact.numbers.iter().enumerate() {
        let place = Rect::new(MARGIN, y, ROOM, tall);
        let pressed = pad.fix(place, Action::Write(number.clone()));
        row(canvas, place, index == 0, index + 1 == count, pressed);
        let corner = at(MARGIN + 14.0, place.center().y - 12.0);
        icons::draw(canvas, &icons::MESSAGE, corner, 24.0, theme::TEXT);
        let top = place.center().y - f32::midpoint(strong.line, small.line);
        let left = MARGIN + 52.0;
        canvas.text(at(left, top), strong, theme::TEXT, &readable(number));
        let kind = match national(number).get(..2) {
            Some("06" | "07") => "Mobile",
            Some("01" | "02" | "03" | "04" | "05" | "09") => "Fixe",
            _ => "Autre",
        };
        canvas.text(at(left, top + strong.line), small, theme::TEXT_SOFT, kind);
        y += tall;
    }
    if let Some(number) = contact.numbers.first() {
        let place = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, ROOM, TOUCH);
        let pressed = pad.fix(place, Action::Write(number.clone()));
        widgets::button(
            canvas,
            place,
            Kind::Main,
            Some(icons::MESSAGE),
            "Écrire",
            pressed,
        );
    } else {
        let words = "Aucun numéro pour l'instant.";
        canvas.text(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, words);
    }
}

/// Une personne qu'on ajoute ou qu'on change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Sa place dans le carnet, si elle y est déjà.
    pub index: Option<usize>,
    pub name: String,
    pub numbers: Vec<String>,
    pub color: u8,
}

impl Edit {
    /// Ce qui empêche de l'enregistrer.
    pub fn problem(&self) -> Option<&'static str> {
        if self.name.trim().is_empty() {
            return Some("Il manque un nom.");
        }
        let written = |number: &&String| !number.trim().is_empty();
        let wrong = |number: &String| dialled(number).is_none();
        let wrong = self.numbers.iter().filter(written).any(wrong);
        wrong.then_some("Un des numéros n'en est pas un.")
    }

    pub fn contact(&self) -> Contact {
        Contact {
            name: self.name.trim().to_owned(),
            color: self.color,
            numbers: self
                .numbers
                .iter()
                .filter_map(|number| dialled(number))
                .collect(),
        }
    }

    /// Dessine les champs. `focus` est celui qu'on remplit, et `bottom` le haut du clavier.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        pad: &mut Pad<Action>,
        focus: Option<Focus>,
        bottom: f32,
    ) {
        canvas.clipped(0.0, bottom, |canvas| {
            canvas.fill(Rect::new(0.0, 0.0, WIDTH, bottom), theme::BACKGROUND);
            let typing = focus.is_some();
            let small = canvas.line(text::DETAIL);
            let high = if typing { 96.0 } else { 120.0 };
            // En écrivant, les champs du bas passent devant l'affiche.
            let rank = match focus {
                Some(Focus::Number(rank)) => rank,
                _ => 0,
            };
            let mut y = 8.0;
            if rank == 0 {
                let name = if self.name.is_empty() {
                    "?"
                } else {
                    &self.name
                };
                poster(canvas, Rect::new(MARGIN, y, ROOM, high), name, self.color);
                y += high + 12.0;
                canvas.text(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, "Nom");
                y += small + 4.0;
                let place = Rect::new(MARGIN, y, ROOM, FIELD);
                pad.fix(place, Action::Focus(Focus::Name));
                field(
                    canvas,
                    place,
                    &self.name,
                    "Comment la personne s'appelle",
                    focus == Some(Focus::Name),
                );
                y += FIELD + 10.0;
            }
            canvas.text(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, "Numéro");
            y += small + 4.0;
            let skipped = rank.saturating_sub(2);
            for (index, number) in self.numbers.iter().enumerate().skip(skipped) {
                let place = Rect::new(MARGIN, y, ROOM, FIELD);
                let active = focus == Some(Focus::Number(index));
                pad.fix(place, Action::Focus(Focus::Number(index)));
                let number = if active {
                    number.clone()
                } else {
                    readable(number)
                };
                field(canvas, place, &number, "06…", active);
                y += FIELD + 8.0;
            }
            if typing {
                return;
            }
            let foot = bottom - MARGIN - TOUCH;
            let colors = y + TOUCH + 12.0 + small + 48.0;
            if self.numbers.len() < MOST_NUMBERS && colors < foot {
                let place = Rect::new(MARGIN, y, ROOM, TOUCH);
                let pressed = pad.fix(place, Action::MoreNumbers);
                let label = "Ajouter un numéro";
                widgets::button(
                    canvas,
                    place,
                    Kind::Secondary,
                    Some(icons::ADD),
                    label,
                    pressed,
                );
                y += TOUCH + 12.0;
            }
            canvas.text(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, "Couleur");
            y += small + 6.0;
            let width = (ROOM - 36.0) / 4.0;
            let mut x = MARGIN;
            for color in (0..4_u8).take(PAPERS.len()) {
                let place = Rect::new(x, y, width, 44.0);
                pad.fix(place, Action::Color(color));
                canvas.rounded(place, theme::RADIUS, paper(color));
                if color == self.color {
                    crate::paint::dot(canvas, place, theme::BACKGROUND);
                }
                x += width + 12.0;
            }
            self.foot(canvas, pad, foot);
        });
    }

    fn foot(&self, canvas: &mut Canvas, pad: &mut Pad<Action>, top: f32) {
        let ready = self.problem().is_none();
        let kind = if ready { Kind::Main } else { Kind::Disabled };
        let (left, right) = match self.index {
            Some(_) => {
                let [left, right] = widgets::pair(top);
                (Some(left), right)
            }
            None => (None, Rect::new(MARGIN, top, ROOM, TOUCH)),
        };
        if let Some(place) = left {
            let pressed = pad.fix(place, Action::AskErase);
            widgets::button(
                canvas,
                place,
                Kind::Danger,
                Some(icons::TRASH),
                "Effacer",
                pressed,
            );
        }
        let pressed = pad.fix(right, Action::Keep) && ready;
        widgets::button(canvas, right, kind, None, "Enregistrer", pressed);
    }
}

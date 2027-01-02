//! La liste des conversations, et le choix de qui reçoit un nouveau message.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    clock::Clock,
    icons, text,
    theme::{self, MARGIN},
};
use commun::messages::{self, dialled, readable};

use crate::{
    Action, Focus,
    book::Book,
    pad::Pad,
    paint::{ROOM, dot, empty, field, notice, row, tile},
    people::matching,
};

const TILE: f32 = 44.0;
const DAY: i64 = 86_400;

/// Quand, en peu de place : l'heure, « Hier », un jour de la semaine, puis la date.
fn when(at: i64, now: i64) -> String {
    let day = Clock::day(at, now);
    match day.as_str() {
        "Aujourd'hui" => Clock::at(at).time(),
        "Hier" => day,
        _ if (0..6 * DAY).contains(&(now - at)) => Clock::at(at).weekday_name().to_owned(),
        _ => day,
    }
}

/// Les conversations, de la plus récente à la plus ancienne.
pub fn list(canvas: &mut Canvas, pad: &mut Pad<Action>, book: &Book, bottom: f32, now: i64) {
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, bottom), theme::BACKGROUND);
    let mut top = 8.0;
    if book.threads.is_empty() {
        let detail = book
            .trouble()
            .unwrap_or("Les messages que tu reçois et que tu écris arrivent ici.");
        empty(canvas, &icons::MESSAGE, "Aucun message", detail);
        return;
    }
    if let Some(trouble) = book.trouble() {
        top += notice(canvas, top, trouble) + 10.0;
    }
    let (strong, body) = (canvas.sized(text::BODY_STRONG), canvas.sized(text::DETAIL));
    let high = (strong.line + body.line + 24.0).max(68.0);
    let count = book.threads.len();
    let mut height = 12.0;
    for _ in 0..count {
        height += high;
    }
    let window = Rect::new(0.0, top, WIDTH, bottom - top);
    let offset = pad.open(window, height);
    canvas.clipped(top, bottom, |canvas| {
        let mut y = top - offset;
        for (index, thread) in book.threads.iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, high);
            y += high;
            if place.y > bottom || y < top {
                continue;
            }
            let zone = Rect::new(MARGIN, place.y + offset, ROOM, high);
            let pressed = pad.add(zone, Action::Open(thread.number.clone()));
            let paper = row(canvas, place, index == 0, index + 1 == count, pressed);
            let middle = place.center().y;
            let face = Rect::new(MARGIN + 14.0, middle - TILE / 2.0, TILE, TILE);
            tile(canvas, face, book.contact(&thread.number));
            let fresh = thread.unread > 0;
            if fresh {
                dot(canvas, face, paper);
            }
            let left = face.x + TILE + 14.0;
            let right = MARGIN + ROOM - 14.0;
            let line = middle - f32::midpoint(strong.line, body.line);
            let time = when(thread.last.at, now);
            let width = canvas.measure(body, &time);
            canvas.text(at(right - width, line + 2.0), body, theme::TEXT_SOFT, &time);
            let name = book.name(&thread.number);
            let name = canvas.shortened(strong, &name, right - width - 10.0 - left);
            canvas.text(at(left, line), strong, theme::TEXT, &name);
            let mut words = messages::plain(&thread.last.text).replace('\n', " ");
            if !thread.last.is_received() {
                words.insert_str(0, "Toi : ");
            }
            let (style, color) = if fresh {
                (
                    text::Style {
                        size: body.size,
                        line: body.line,
                        ..strong
                    },
                    theme::TEXT,
                )
            } else {
                (body, theme::TEXT_SOFT)
            };
            let words = canvas.shortened(style, &words, right - left);
            canvas.text(at(left, line + strong.line), style, color, &words);
        }
    });
}

/// Ce que propose l'écran « Nouveau » pour ces lettres : le nom de chacun et son numéro.
pub fn choices(book: &Book, wanted: &str) -> Vec<(Option<usize>, String)> {
    let mut found = Vec::new();
    // Ce qui est tapé est déjà un numéro entier.
    if let Some(number) = dialled(wanted)
        && book.contact(&number).is_none()
    {
        found.push((None, number));
    }
    for index in matching(&book.contacts, wanted) {
        let numbers = book.contacts.get(index).map(|contact| &contact.numbers);
        found.extend(
            numbers
                .into_iter()
                .flatten()
                .map(|n| (Some(index), n.clone())),
        );
    }
    found
}

/// Choisir à qui écrire.
pub fn choose(
    canvas: &mut Canvas,
    pad: &mut Pad<Action>,
    book: &Book,
    (wanted, active): (&str, bool),
    bottom: f32,
) {
    let small = canvas.line(text::DETAIL);
    let top = 8.0 + small + 4.0 + 48.0 + 10.0;
    let (strong, body) = (canvas.sized(text::BODY_STRONG), canvas.sized(text::DETAIL));
    let high = (strong.line + body.line + 18.0).max(60.0);
    let found = choices(book, wanted);
    let mut height = 12.0;
    for _ in &found {
        height += high;
    }
    let offset = pad.open(Rect::new(0.0, top, WIDTH, bottom - top), height);
    canvas.clipped(top, bottom, |canvas| {
        canvas.fill(Rect::new(0.0, top, WIDTH, bottom - top), theme::BACKGROUND);
        if found.is_empty() {
            let words = if wanted.is_empty() {
                "Tape un numéro. Ton carnet de contacts est encore vide."
            } else {
                "Personne dans ton carnet. Tu peux taper un numéro entier."
            };
            canvas.paragraph(at(MARGIN, top), text::BODY, theme::TEXT_SOFT, words, ROOM);
        }
        let mut y = top - offset;
        for (rank, (index, number)) in found.iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, high);
            y += high;
            if place.y > bottom || y < top {
                continue;
            }
            let zone = Rect::new(MARGIN, place.y + offset, ROOM, high);
            let pressed = pad.add(zone, Action::Write(number.clone()));
            row(canvas, place, rank == 0, rank + 1 == found.len(), pressed);
            let middle = place.center().y;
            let contact = index.and_then(|index| book.contacts.get(index));
            let face = Rect::new(MARGIN + 14.0, middle - 20.0, 40.0, 40.0);
            tile(canvas, face, contact);
            let left = face.x + 54.0;
            let line = middle - f32::midpoint(strong.line, body.line);
            let name = contact.map_or("Écrire à ce numéro", |contact| &contact.name);
            let name = canvas.shortened(strong, name, MARGIN + ROOM - 14.0 - left);
            canvas.text(at(left, line), strong, theme::TEXT, &name);
            let number = readable(number);
            canvas.text(
                at(left, line + strong.line),
                body,
                theme::TEXT_SOFT,
                &number,
            );
        }
    });
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, top), theme::BACKGROUND);
    canvas.text(at(MARGIN, 8.0), text::DETAIL, theme::TEXT_SOFT, "À");
    let place = Rect::new(MARGIN, 12.0 + small, ROOM, 48.0);
    pad.fix(place, Action::Focus(Focus::To));
    field(canvas, place, wanted, "Un nom ou un numéro", active);
}

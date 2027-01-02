//! Une conversation : des bulles, et de quoi écrire la suite.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    clock::Clock,
    icons, text,
    theme::{self, MARGIN},
    widgets::{self, Kind, TOUCH},
};
use commun::{
    messages::{self, Message, Status, dialled, national},
    sms::{self, MOST_PARTS},
};

use crate::{
    Action, Focus,
    book::Book,
    pad::Pad,
    paint::{ROOM, caret},
};

/// Messages montrés : les derniers de la conversation.
const MOST: usize = 200;
/// Largeur d'une bulle, au plus, et espace autour de son texte.
const BUBBLE: f32 = 264.0;
const PADDING: (f32, f32) = (14.0, 9.0);
const GAP: f32 = 6.0;
/// Lignes montrées dans ce qu'on écrit.
const LINES: usize = 4;
/// Diamètre du bouton d'envoi.
const SEND: f32 = 48.0;

/// Un élément de la conversation, à sa place.
enum Piece {
    Day(String),
    Bubble {
        lines: Vec<String>,
        width: f32,
        mine: bool,
        /// Un contour seulement : il n'est pas parti.
        hollow: bool,
    },
    /// Ce qu'est devenu un message, et vrai si quelque chose ne va pas.
    Fate(String, bool),
    /// Effacer, et réessayer si c'est vrai.
    Answers(u32, bool),
}

/// Les bulles, mesurées une fois pour toutes.
#[derive(Default)]
pub struct Talk {
    pieces: Vec<(f32, f32, Piece)>,
    height: f32,
    /// Le numéro montré. Vide s'il faut mesurer de nouveau.
    number: String,
}

fn fate(message: &Message, last: bool, trouble: bool, now: i64) -> Option<(String, bool)> {
    Some(match message.status {
        Status::New | Status::Read => return None,
        Status::Sent if !last => return None,
        Status::Sent => {
            let day = Clock::day(message.at, now);
            let time = Clock::at(message.at).time();
            let when = match day.as_str() {
                "Aujourd'hui" => format!("à {time}"),
                "Hier" => format!("hier à {time}"),
                _ => format!("le {day}"),
            };
            (format!("Envoyé {when}"), false)
        }
        Status::Sending => ("Il part".to_owned(), false),
        Status::Waiting if trouble => ("Pas encore parti, pas de réseau".to_owned(), true),
        Status::Waiting => ("Il va partir".to_owned(), false),
        Status::Failed => ("Il n'est pas parti".to_owned(), true),
    })
}

impl Talk {
    /// Quelque chose a changé : tout est à mesurer de nouveau.
    pub fn forget(&mut self) {
        self.number.clear();
    }

    fn push(&mut self, height: f32, gap: f32, piece: Piece) {
        self.pieces.push((self.height, height, piece));
        self.height += height + gap;
    }

    fn measure(&mut self, canvas: &mut Canvas, book: &Book, number: &str, now: i64) {
        let wanted = national(number);
        let same = |message: &&Message| national(&message.number) == wanted;
        let mut messages: Vec<&Message> =
            book.messages.iter().rev().filter(same).take(MOST).collect();
        messages.reverse();
        *self = Self {
            number: number.to_owned(),
            height: 12.0,
            ..Self::default()
        };
        let body = canvas.sized(text::BODY);
        let small = canvas.line(text::DETAIL);
        let mut day = String::new();
        let last = messages
            .iter()
            .rposition(|message| message.status == Status::Sent);
        for (index, message) in messages.iter().enumerate() {
            let today = Clock::day(message.at, now);
            if today != day {
                self.push(small, 10.0, Piece::Day(today.clone()));
                day = today;
            }
            let text = messages::plain(&message.text);
            let room = BUBBLE - 2.0 * PADDING.0;
            let mut lines = Vec::new();
            for paragraph in text.trim_end().split('\n') {
                lines.extend(canvas.wrap(body, paragraph, room));
            }
            let (mut width, mut height) = (0.0_f32, 2.0 * PADDING.1);
            for line in &lines {
                width = width.max(canvas.measure(body, line));
                height += body.line;
            }
            let bubble = Piece::Bubble {
                lines,
                width: width + 2.0 * PADDING.0,
                mine: !message.is_received(),
                hollow: matches!(message.status, Status::Waiting | Status::Failed),
            };
            self.push(height, GAP, bubble);
            let trouble = book.trouble().is_some();
            if let Some((words, wrong)) = fate(message, last == Some(index), trouble, now) {
                self.push(small, 10.0, Piece::Fate(words, wrong));
                if matches!(message.status, Status::Waiting | Status::Failed) {
                    let again = message.status == Status::Failed;
                    self.push(TOUCH, 12.0, Piece::Answers(message.id, again));
                }
            }
        }
        self.height += 6.0;
    }

    /// Dessine les bulles dans la bande qui finit à `bottom`.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        pad: &mut Pad<Action>,
        book: &Book,
        number: &str,
        (bottom, now): (f32, i64),
    ) {
        if self.number != number {
            self.measure(canvas, book, number, now);
        }
        let window = Rect::new(0.0, 0.0, WIDTH, bottom);
        let offset = pad.open(window, self.height);
        // Une conversation courte est posée en bas, près de ce qu'on écrit.
        let rest = (bottom - self.height).max(0.0);
        canvas.clipped(0.0, bottom, |canvas| {
            canvas.fill(window, theme::BACKGROUND);
            for (top, height, piece) in &self.pieces {
                let y = top + rest - offset;
                if y + height < 0.0 || y > bottom {
                    continue;
                }
                let place = Rect::new(MARGIN, y, ROOM, *height);
                draw_piece(canvas, pad, place, offset, piece);
            }
        });
    }
}

fn draw_piece(canvas: &mut Canvas, pad: &mut Pad<Action>, place: Rect, offset: f32, piece: &Piece) {
    let right = place.x + place.w;
    match piece {
        Piece::Day(day) => canvas.centered(place, text::DETAIL, theme::TEXT_SOFT, day),
        Piece::Bubble {
            lines,
            width,
            mine,
            hollow,
        } => {
            let x = if *mine { right - width } else { place.x };
            let bubble = Rect::new(x, place.y, *width, place.h);
            let (paper, ink) = match (mine, hollow) {
                (true, true) => (theme::OUTLINE, theme::TEXT),
                (true, false) => (theme::TEXT, theme::BACKGROUND),
                (false, _) => (theme::SURFACE, theme::TEXT),
            };
            canvas.rounded(bubble, theme::RADIUS, paper);
            if *hollow {
                canvas.rounded(bubble.inset(2.0), theme::RADIUS - 2.0, theme::BACKGROUND);
            }
            let style = canvas.sized(text::BODY);
            let mut y = place.y + PADDING.1;
            for line in lines {
                canvas.text(at(x + PADDING.0, y), style, ink, line);
                y += style.line;
            }
        }
        Piece::Fate(words, wrong) => {
            let x = right - canvas.measure(text::DETAIL, words);
            canvas.text(at(x, place.y), text::DETAIL, theme::TEXT_SOFT, words);
            if *wrong {
                let corner = at(x - 24.0, place.center().y - 10.0);
                icons::draw(canvas, &icons::ALERT, corner, 20.0, theme::GLUE);
            }
        }
        Piece::Answers(id, again) => {
            let [left, right] = widgets::pair(place.y);
            let mut button = |place: Rect, icon, label, action| {
                let inside = Rect::new(place.x, place.y + offset, place.w, place.h);
                let pressed = pad.add(inside, action);
                widgets::button(canvas, place, Kind::Secondary, icon, label, pressed);
            };
            button(left, Some(icons::TRASH), "Effacer", Action::Erase(*id));
            if *again {
                button(right, None, "Réessayer", Action::Retry(*id));
            }
        }
    }
}

/// Vrai si ce texte peut partir.
pub fn can_leave(text: &str) -> bool {
    !text.trim().is_empty() && sms::count(text).parts <= MOST_PARTS
}

/// Ce qu'on écrit, posé au-dessus de `bottom`. Renvoie son bord du haut.
pub fn composer(
    canvas: &mut Canvas,
    pad: &mut Pad<Action>,
    (number, draft): (&str, &str),
    bottom: f32,
    active: bool,
) -> f32 {
    let style = canvas.sized(text::BODY);
    if dialled(number).is_none() {
        let words = "C'est un envoi automatique : on ne peut pas y répondre.";
        let height = canvas
            .wrap(text::DETAIL, words, ROOM)
            .iter()
            .fold(0.0, |high, _| high + canvas.line(text::DETAIL));
        let top = bottom - height - MARGIN;
        canvas.fill(
            Rect::new(0.0, top - 8.0, WIDTH, bottom - top + 8.0),
            theme::BACKGROUND,
        );
        canvas.paragraph(at(MARGIN, top), text::DETAIL, theme::TEXT_SOFT, words, ROOM);
        return top - 8.0;
    }
    let width = ROOM - SEND - 8.0;
    let mut lines = Vec::new();
    for paragraph in draft.split('\n') {
        lines.extend(canvas.wrap(style, paragraph, width - 32.0));
    }
    let hidden = lines.len().saturating_sub(LINES);
    let lines = lines.split_off(hidden);
    let mut height = 24.0;
    for _ in &lines {
        height += style.line;
    }
    let height = height.max(SEND);
    let margin = if active { 8.0 } else { MARGIN };
    let field = Rect::new(MARGIN, bottom - margin - height, width, height);
    let small = canvas.line(text::DETAIL);
    let top = field.y - if active { small + 14.0 } else { 8.0 };
    canvas.fill(Rect::new(0.0, top, WIDTH, bottom - top), theme::BACKGROUND);
    if active {
        let count = sms::count(draft);
        let (left, color) = if count.parts > MOST_PARTS {
            ("Trop long".to_owned(), theme::DANGER)
        } else {
            (format!("{} SMS", count.parts), theme::TEXT_SOFT)
        };
        let y = top + 8.0;
        canvas.text(at(MARGIN, y), text::DETAIL, color, &left);
        let right = format!("{} sur {}", count.used, count.room);
        let x = MARGIN + ROOM - canvas.measure(text::DETAIL, &right);
        canvas.text(at(x, y), text::DETAIL, theme::TEXT_SOFT, &right);
    }
    pad.fix(field, Action::Focus(Focus::Message));
    let border = if active { theme::TEXT } else { theme::OUTLINE };
    canvas.rounded(field, theme::RADIUS, border);
    canvas.rounded(field.inset(2.0), theme::RADIUS - 2.0, theme::SURFACE);
    let mut end = (field.x + 16.0, field.center().y - style.line / 2.0);
    if draft.is_empty() {
        let indent = if active { 12.0 } else { 0.0 };
        let place = at(end.0 + indent, end.1);
        canvas.text(place, style, theme::TEXT_SOFT, "Ton message");
    } else {
        let mut y = field.y + 12.0;
        for line in &lines {
            let wide = canvas.text(at(field.x + 16.0, y), style, theme::TEXT, line);
            end = (field.x + 18.0 + wide, y);
            y += style.line;
        }
    }
    if active {
        caret(canvas, end.0 + 2.0, end.1, style.line);
    }
    let ready = can_leave(draft);
    let round = Rect::new(MARGIN + ROOM - SEND, field.y + field.h - SEND, SEND, SEND);
    let pressed = pad.fix(round, Action::Send) && ready;
    let (paper, ink) = match (ready, pressed) {
        (false, _) => (theme::SURFACE_HIGH, theme::TEXT_SOFT),
        (_, true) => (theme::TEXT, theme::BACKGROUND),
        _ => (theme::PATCH, theme::ON_PATCH),
    };
    let center = round.center();
    canvas.disc(center, SEND / 2.0, paper);
    icons::draw(
        canvas,
        &icons::UP,
        at(center.x - 12.0, center.y - 12.0),
        24.0,
        ink,
    );
    top
}

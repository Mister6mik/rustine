//! L'étagère : un dos par livre.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    scroll::Scroll,
    text::{self, Style},
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

use crate::library::{Card, Library};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Une rangée, et la place entre deux.
const ROW: f32 = 232.0;
const GAP: f32 = 16.0;
/// Bas des livres, dans leur rangée.
const BOARD: f32 = 220.0;
const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
const COLORS: [Color; 5] = [
    Color::Exact([0xff, 0xd2, 0x3f]),
    Color::Exact([0x5c, 0xc8, 0xde]),
    Color::Exact([0xff, 0xff, 0xff]),
    Color::Exact([0xff, 0xa3, 0xb1]),
    Color::Exact([0xb9, 0xc4, 0xca]),
];
/// À chaque bout d'un dos, la place du trait.
const ENDS: f32 = 30.0;
const NAME: Style = Style {
    most: 1.25,
    ..text::LABEL.exactly(17.0 / 18.0)
};

/// Ce que l'utilisateur demande.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Ouvrir ce livre, compté sur l'étagère.
    Open(usize),
    Resume,
}

#[derive(Default)]
pub struct Shelf {
    scroll: Scroll,
    window: Rect,
    height: f32,
    places: Vec<Rect>,
    press: Press,
    button: Option<Rect>,
    shown: Option<(f32, Option<Point>, Option<usize>)>,
}

impl Shelf {
    pub fn release(&mut self) {
        self.scroll.release();
        self.press = Press::default();
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Wish> {
        if let Some(button) = self.button
            && self.press.handle(touch, &[button]).is_some()
        {
            return Some(Wish::Resume);
        }
        let point = self.scroll.touch(touch, self.window, self.height)?;
        let place = self.places.iter().position(|place| place.contains(point));
        place.map(Wish::Open)
    }

    /// `current` : le fichier du livre en cours. `notice` : ce qu'il faut dire d'abord.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        library: &Library,
        current: Option<&str>,
        notice: Option<&str>,
        full: bool,
    ) {
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        let state = Some((offset, held, self.press.current()));
        if !full && self.shown == state {
            return;
        }
        self.shown = state;
        canvas.clear(theme::BACKGROUND);
        let volumes = library.volumes().unwrap_or_default();
        let known = volumes.iter().any(|volume| Some(&*volume.file) == current);
        let button = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, ROOM, TOUCH);
        self.button = known.then_some(button);
        let bottom = if known {
            button.y - 12.0
        } else {
            canvas.height()
        };
        self.window = Rect::new(0.0, 0.0, WIDTH, bottom);

        let mut top = MARGIN;
        let refused = refusal(library.refused());
        for words in notice.into_iter().chain(refused.as_deref()) {
            let place = at(MARGIN, top - offset);
            let used = canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, words, ROOM);
            top += used + 12.0;
        }
        self.places.clear();
        let mut x = 6.0;
        canvas.clipped(0.0, bottom, |canvas| {
            let (mut board, mut last, mut patch) = (true, COLORS.len(), None);
            for volume in volumes {
                let (width, height) = spine(canvas, &volume.card);
                if x + width > ROOM {
                    (x, top, board) = (6.0, top + ROW + GAP, true);
                }
                if std::mem::take(&mut board) {
                    let y = top - offset + 226.0;
                    let line = [at(MARGIN + 3.0, y), at(MARGIN + ROOM - 3.0, y)];
                    canvas.stroke(&line, 6.0, theme::LINE);
                }
                let place = Rect::new(MARGIN + x, top + BOARD - height, width, height);
                // Tout le haut de la rangée est à lui : un livre fin est plus facile à viser.
                let whole = Rect::new(place.x - 2.0, top, width + 4.0, ROW);
                self.places.push(whole);
                x += width + 4.0;
                let pulled = held.is_some_and(|point| whole.contains(point))
                    || library.opening() == Some(&*volume.file);
                let lift = if pulled { 12.0 } else { 0.0 };
                let place = Rect {
                    y: place.y - offset - lift,
                    ..place
                };
                // Deux voisins n'ont pas la même couleur.
                let mut color = mixed(&volume.card.title) % COLORS.len();
                if color == last {
                    color = (color + 1) % COLORS.len();
                }
                last = color;
                if place.y < bottom && place.y + height > 0.0 {
                    draw_spine(canvas, place, color, &volume.card.title);
                }
                if Some(&*volume.file) == current {
                    patch = Some(at(place.x + width - 4.0, place.y + 4.0));
                }
            }
            // Par-dessus le livre d'à côté.
            if let Some(corner) = patch {
                canvas.disc(corner, 15.0, theme::BACKGROUND);
                canvas.disc(corner, 10.0, theme::PATCH);
            }
        });
        self.height = top + ROW + MARGIN;
        if known {
            let pressed = self.press.current().is_some();
            let label = "Reprendre la lecture";
            widgets::button(canvas, button, Kind::Main, None, label, pressed);
        }
    }
}

/// Ce qui n'a pas pu être rangé.
fn refusal(files: &[String]) -> Option<String> {
    match files {
        [] => None,
        [file] => Some(format!("« {file} » est illisible ou verrouillé.")),
        files => Some(format!(
            "{} fichiers sont illisibles ou verrouillés.",
            files.len()
        )),
    }
}

/// Largeur et hauteur d'un livre : la première suit sa longueur, l'autre celle de son titre.
fn spine(canvas: &mut Canvas, card: &Card) -> (f32, f32) {
    let letters = u32::try_from(card.letters).unwrap_or(u32::MAX);
    let width = 34.0 + f64::from(letters).sqrt() / 40.0;
    #[allow(clippy::cast_possible_truncation, reason = "un petit nombre")]
    let width = width.round() as f32;
    let tall = canvas.measure(NAME, &card.title) + 2.0 * ENDS;
    (width.clamp(42.0, 62.0), tall.round().clamp(164.0, 206.0))
}

/// Un nombre tiré du titre, toujours le même.
fn mixed(title: &str) -> usize {
    title.bytes().fold(5, |mixed: usize, byte| {
        mixed.wrapping_mul(33).wrapping_add(usize::from(byte)) % 9973
    })
}

/// Le dos d'un livre, de la couleur de rang `color`.
pub fn draw_spine(canvas: &mut Canvas, place: Rect, color: usize, title: &str) {
    let color = COLORS.get(color).copied().unwrap_or(theme::GLUE);
    canvas.rounded(place, 5.0, color);
    for y in [place.y + 18.0, place.y + place.h - 18.0] {
        let line = [at(place.x + 8.0, y), at(place.x + place.w - 8.0, y)];
        canvas.stroke(&line, 4.0, INK);
    }
    let mut style = canvas.sized(NAME);
    style.line = style.size * 1.15;
    let room = place.h - 2.0 * ENDS + 2.0;
    // Un livre épais a la place d'un titre sur deux lignes.
    let lines = canvas.wrap(style, title, room);
    let lines = match &*lines {
        [first, rest @ ..] if !rest.is_empty() && place.w >= 2.0 * style.line + 12.0 => {
            let rest = canvas.shortened(style, &rest.join(" "), room);
            vec![first.clone(), rest]
        }
        _ => vec![canvas.shortened(style, title, room)],
    };
    let height: f32 = lines.iter().map(|_| style.line).sum();
    let mut left = place.center().x - height / 2.0;
    for line in lines {
        canvas.upward(at(left, place.y + place.h - ENDS), style, INK, &line);
        left += style.line;
    }
}

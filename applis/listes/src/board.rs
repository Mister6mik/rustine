//! Toutes les listes, en cartes : ce qui reste est écrit en grand.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons,
    scroll::Scroll,
    text,
    theme::{self, Color, MARGIN},
    widgets::{Kind, Touch},
};

use crate::{
    foot::{Foot, Hit, Notice},
    store::{List, MOST_LISTS},
};

const COLUMN: f32 = 158.0;
const GAP: f32 = 12.0;
const PADDING: f32 = 14.0;
/// Hauteur du grand chiffre.
const NUMBER: f32 = 60.0;

const DARK: Color = Color::Exact([0x14, 0x17, 0x1a]);

/// Papier et encre d'une carte. La troisième suit le thème, pour rester visible de jour.
const PAPERS: [(Color, Color); 4] = [
    (Color::Exact([0xff, 0xd2, 0x3f]), DARK),
    (Color::Exact([0x5c, 0xc8, 0xde]), DARK),
    (theme::TEXT, theme::BACKGROUND),
    (Color::Exact([0xff, 0xa3, 0xb1]), DARK),
];

/// Ce que l'utilisateur a choisi.
#[derive(Clone, Copy, Debug)]
pub enum Choice {
    New,
    Open(usize),
    Notice,
}

#[derive(Default)]
pub struct Board {
    scroll: Scroll,
    window: Rect,
    height: f32,
    places: Vec<Rect>,
    foot: Foot,
}

impl Board {
    /// Ce qui change l'image quand le doigt bouge.
    pub fn state(&self) -> (f32, Option<Point>, Option<usize>) {
        let scroll = &self.scroll;
        (scroll.offset(), scroll.held(), self.foot.pressed())
    }

    pub fn release(&mut self) {
        self.scroll.release();
        self.foot.release();
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        match self.foot.touch(touch) {
            Some(Hit::Notice) => return Some(Choice::Notice),
            Some(Hit::Button(_)) => return Some(Choice::New),
            None => {}
        }
        let point = self.scroll.touch(touch, self.window, self.height)?;
        let card = self.places.iter().position(|place| place.contains(point));
        card.map(Choice::Open)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, lists: &[List], notice: Notice<'_>) {
        canvas.clear(theme::BACKGROUND);
        let button = if lists.len() < MOST_LISTS {
            (Kind::Main, Some(icons::ADD), "Nouvelle liste")
        } else {
            (Kind::Disabled, None, "Plus de place pour une liste")
        };
        let bottom = self.foot.draw(canvas, &[button], notice);
        self.window = Rect::new(0.0, 0.0, WIDTH, bottom);
        self.places.clear();
        if lists.is_empty() {
            self.height = 0.0;
            let middle = bottom / 2.0;
            let room = WIDTH - 2.0 * MARGIN;
            let title = at(MARGIN, middle - 48.0);
            let high = canvas.paragraph(title, text::TITLE, theme::TEXT, "Aucune liste", room);
            let hint = "Les courses, la valise, les livres à lire : chacune a sa carte, avec ce qu'il reste à faire.";
            let place = at(MARGIN, title.y + high + 8.0);
            canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, room);
            return;
        }
        let words = canvas.line(text::LABEL) + canvas.line(text::DETAIL);
        let high = (PADDING + NUMBER + 4.0 + words + PADDING).max(COLUMN);
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        let mut y = 8.0;
        for pair in lists.chunks(2) {
            for (_, x) in pair.iter().zip([MARGIN, MARGIN + COLUMN + GAP]) {
                self.places.push(Rect::new(x, y, COLUMN, high));
            }
            y += high + GAP;
        }
        self.height = y;
        canvas.clipped(0.0, bottom, |canvas| {
            for (list, place) in lists.iter().zip(&self.places) {
                let pressed = held.is_some_and(|point| place.contains(point));
                let shown = Rect {
                    y: place.y - offset,
                    ..*place
                };
                if shown.y < bottom && shown.y + high > 0.0 {
                    draw_card(canvas, shown, list, pressed);
                }
            }
        });
    }
}

fn draw_card(canvas: &mut Canvas, place: Rect, list: &List, pressed: bool) {
    let worn = PAPERS.get(usize::from(list.color)).copied();
    let (paper, ink) = worn.unwrap_or((theme::TEXT, theme::BACKGROUND));
    canvas.rounded(place, theme::RADIUS, paper);
    if pressed {
        canvas.rounded(place.inset(4.0), theme::RADIUS - 4.0, ink);
        canvas.rounded(place.inset(7.0), theme::RADIUS - 7.0, paper);
    }
    let (x, room) = (place.x + PADDING, place.w - 2.0 * PADDING);
    let top = place.y + PADDING;
    if list.is_finished() {
        let point = |dx: f32, dy: f32| at(x + dx, top + dy);
        let tick = [point(6.0, 30.0), point(22.0, 46.0), point(52.0, 12.0)];
        canvas.stroke(&tick, 10.0, ink);
    } else {
        let number = list.left().to_string();
        let style = text::HOUR.exactly(64.0 / 88.0);
        canvas.text(at(x - 2.0, top), style, ink, &number);
    }
    let (name, detail) = (canvas.sized(text::LABEL), canvas.sized(text::DETAIL));
    let line = place.y + place.h - 12.0 - detail.line;
    let words = match list.items.len() {
        0 => "vide".to_owned(),
        _ if list.is_finished() => "tout est fait".to_owned(),
        count => format!("sur {count}"),
    };
    canvas.text(at(x, line), detail, ink, &words);
    let words = canvas.shortened(name, &list.name, room);
    canvas.text(at(x, line - name.line), name, ink, &words);
}

//! Les fichiers reçus, et de quoi les retirer.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::{self, Clock},
    dialog::{Answer, Dialog},
    icons,
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    units,
    widgets::{Kind, Touch},
};

use crate::{
    shelf::{Item, Shelf},
    view,
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const ROW: f32 = 64.0;

pub struct List {
    shelf: Shelf,
    items: Vec<Item>,
    room: u64,
    scroll: Scroll,
    window: Rect,
    height: f32,
    rows: Vec<Rect>,
    /// Le fichier à retirer, et la question.
    asking: Option<(usize, Dialog)>,
    shown: Option<(f32, Option<Point>)>,
}

impl List {
    pub fn new(shelf: Shelf) -> Self {
        Self {
            items: shelf.all(),
            room: shelf.room(),
            shelf,
            scroll: Scroll::default(),
            window: Rect::default(),
            height: 0.0,
            rows: Vec::new(),
            asking: None,
            shown: None,
        }
    }

    pub fn release(&mut self) {
        self.scroll.release();
    }

    /// Ferme la question. Faux s'il n'y en a pas.
    pub fn back(&mut self) -> bool {
        self.shown = None;
        self.asking.take().is_some()
    }

    pub fn touch(&mut self, touch: Touch) {
        if let Some((index, dialog)) = &mut self.asking {
            let Some(answer) = dialog.touch(touch) else {
                return;
            };
            if let Some(item) = self.items.get(*index)
                && answer == 1
                && let Err(e) = self.shelf.remove(&item.name)
            {
                eprintln!("fichier : {e}");
            }
            (self.items, self.room) = (self.shelf.all(), self.shelf.room());
            self.back();
            return;
        }
        let Some(point) = self.scroll.touch(touch, self.window, self.height) else {
            return;
        };
        let index = self.rows.iter().position(|row| row.contains(point));
        if let Some((index, item)) = index.and_then(|index| Some((index, self.items.get(index)?))) {
            let answers = [
                Answer::new("Garder"),
                Answer::new("Retirer").kind(Kind::Danger),
            ];
            let question = Dialog::new("Retirer ce fichier ?", &item.name, answers);
            self.asking = Some((index, question));
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        let state = Some((offset, held));
        let full = full || self.shown != state;
        if full {
            self.shown = state;
            self.draw_items(canvas, offset, held);
        }
        if let Some((_, dialog)) = &mut self.asking {
            dialog.draw(canvas, full);
        }
    }

    fn draw_items(&mut self, canvas: &mut Canvas, offset: f32, held: Option<Point>) {
        self.window = Rect::new(0.0, 0.0, WIDTH, canvas.height());
        canvas.clear(theme::BACKGROUND);
        self.rows.clear();
        let mut y = 8.0;
        let free = format!("Encore {} de libre.", units::size(self.room));
        let words = if self.items.is_empty() {
            format!("Rien pour l'instant : ce que l'ordinateur envoie arrive ici. {free}")
        } else {
            format!("Touche un fichier pour le retirer. {free}")
        };
        let place = at(MARGIN, y - offset);
        y += canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, &words, ROOM) + 16.0;
        let row = ROW.max(canvas.line(text::LABEL) + canvas.line(text::DETAIL) + 16.0);
        let all: f32 = self.items.iter().map(|_| row).sum();
        if !self.items.is_empty() {
            let paper = Rect::new(MARGIN, y - offset, ROOM, all);
            canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        }
        let now = clock::seconds();
        for (index, item) in self.items.iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, row);
            self.rows.push(place);
            y += row;
            let shown = Rect {
                y: place.y - offset,
                ..place
            };
            if shown.y > canvas.height() || shown.y + row < 0.0 {
                continue;
            }
            if index > 0 {
                canvas.fill(Rect { h: 1.0, ..shown }, theme::LINE);
            }
            let (mut ink, mut soft) = (theme::TEXT, theme::TEXT_SOFT);
            if held.is_some_and(|point| place.contains(point)) {
                canvas.rounded(shown, theme::RADIUS, theme::TEXT);
                (ink, soft) = (theme::BACKGROUND, theme::BACKGROUND);
            }
            let middle = shown.center().y;
            let corner = at(shown.x + 14.0, middle - 12.0);
            icons::draw(canvas, &view::icon(&item.name), corner, 24.0, ink);
            let when = Clock::relative(item.at, now);
            let detail = format!("{when}, {}", units::size(item.size));
            let span = (shown.x + 52.0, shown.x + shown.w - MARGIN, middle);
            view::draw_lines(canvas, span, &item.name, &detail, (ink, soft));
        }
        self.height = y + MARGIN;
    }
}

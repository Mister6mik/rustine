//! « Aa » : la taille du texte, l'interligne, et les chapitres.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, TOUCH, Touch},
};

use crate::{
    book,
    reader::{Place, Reader},
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const BUTTON: f32 = 64.0;
const GAP: f32 = 12.0;
/// Lignes de texte montrées pour essayer.
const TRIED: f32 = 3.0;

/// Ce qui se touche.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Size(bool),
    Spacing(bool),
    Chapter(usize),
}

#[derive(Default)]
pub struct Panel {
    scroll: Scroll,
    window: Rect,
    height: f32,
    places: Vec<(Rect, Target)>,
    shown: Option<(f32, Option<Point>)>,
}

impl Panel {
    pub fn release(&mut self) {
        self.scroll.release();
    }

    /// Vrai si on a choisi un chapitre : la page est à montrer.
    pub fn touch(&mut self, touch: Touch, reader: &mut Reader) -> bool {
        let point = self.scroll.touch(touch, self.window, self.height);
        let hit = point.and_then(|point| self.at(point));
        let setting = match hit {
            Some(Target::Size(larger)) => reader.setting.sized(larger),
            Some(Target::Spacing(wider)) => reader.setting.spaced(wider),
            Some(Target::Chapter(chapter)) => {
                // Le chapitre en cours : on y reste, là où l'on en est.
                if chapter != reader.place.chapter {
                    reader.jump(Place { chapter, letter: 0 });
                }
                return true;
            }
            None => None,
        };
        if let Some(setting) = setting {
            reader.setting = setting;
            self.shown = None;
        }
        false
    }

    fn at(&self, point: Point) -> Option<Target> {
        let mut places = self.places.iter();
        let (_, target) = places.find(|(place, _)| place.contains(point))?;
        Some(*target)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, reader: &Reader, excerpt: &str, full: bool) {
        let state = Some((self.scroll.offset(), self.scroll.held()));
        if !full && self.shown == state {
            return;
        }
        self.shown = state;
        self.window = Rect::new(0.0, 0.0, WIDTH, canvas.height());
        canvas.clear(theme::BACKGROUND);
        let held = self.scroll.held().and_then(|point| self.at(point));
        self.places.clear();
        let offset = self.scroll.offset();
        let setting = reader.setting;
        let steps = [
            (
                "Taille",
                ["A−", "A+"],
                [false, true].map(|up| (Target::Size(up), setting.sized(up))),
            ),
            (
                "Interligne",
                ["−", "+"],
                [false, true].map(|up| (Target::Spacing(up), setting.spaced(up))),
            ),
        ];
        let mut y = MARGIN;
        let label = canvas.sized(text::LABEL);
        for (name, signs, targets) in steps {
            let middle = y - offset + (TOUCH - label.line) / 2.0;
            canvas.text(at(MARGIN, middle), label, theme::TEXT, name);
            let mut x = MARGIN + ROOM - 2.0 * BUTTON - GAP;
            for (sign, (target, possible)) in signs.iter().zip(targets) {
                let place = Rect::new(x, y, BUTTON, TOUCH);
                self.places.push((place, target));
                let kind = if possible.is_some() {
                    Kind::Secondary
                } else {
                    Kind::Disabled
                };
                let pressed = held == Some(target) && possible.is_some();
                let shown = Rect {
                    y: y - offset,
                    ..place
                };
                widgets::button(canvas, shown, kind, None, sign, pressed);
                x += BUTTON + GAP;
            }
            y += TOUCH + GAP;
        }
        y = draw_sample(canvas, reader, excerpt, y, offset);
        canvas.text(at(MARGIN, y - offset), label, theme::TEXT, "Chapitres");
        y += label.line + 8.0;
        self.draw_chapters(canvas, reader, held, y);
    }

    fn draw_chapters(
        &mut self,
        canvas: &mut Canvas,
        reader: &Reader,
        held: Option<Target>,
        top: f32,
    ) {
        let (style, offset) = (canvas.sized(text::BODY), self.scroll.offset());
        let row = (style.line + 24.0).max(TOUCH);
        let mut y = top;
        for (index, chapter) in reader.book.chapters.iter().enumerate() {
            let place = Rect::new(MARGIN, y, ROOM, row);
            y += row;
            self.places.push((place, Target::Chapter(index)));
            let shown = Rect {
                y: place.y - offset,
                ..place
            };
            if shown.y > canvas.height() || shown.y + row < 0.0 {
                continue;
            }
            canvas.fill(Rect { h: 1.0, ..shown }, theme::LINE);
            let pressed = held == Some(Target::Chapter(index));
            if pressed {
                canvas.rounded(shown, theme::RADIUS, theme::TEXT);
            }
            let mut x = MARGIN + 8.0;
            if index == reader.place.chapter {
                canvas.disc(at(x + 5.0, shown.center().y), 5.0, theme::PATCH);
                x += 22.0;
            }
            let ink = if pressed {
                theme::BACKGROUND
            } else {
                theme::TEXT
            };
            let words = canvas.shortened(style, &chapter.title, MARGIN + ROOM - 8.0 - x);
            let line = at(x, shown.center().y - style.line / 2.0);
            canvas.text(line, style, ink, &words);
        }
        self.height = y + MARGIN;
    }
}

/// Quelques lignes de la page, avec ce réglage. Renvoie ce qui vient dessous.
fn draw_sample(canvas: &mut Canvas, reader: &Reader, excerpt: &str, y: f32, offset: f32) -> f32 {
    let style = reader.setting.style(canvas, book::Kind::Paragraph);
    let paper = Rect::new(MARGIN, y - offset, ROOM, TRIED * style.line + 24.0);
    canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
    let lines = canvas.wrap(style, excerpt, ROOM - 24.0);
    let mut line = paper.y + 12.0;
    for text in lines.iter().take(3) {
        canvas.text(at(MARGIN + 12.0, line), style, theme::TEXT, text);
        line += style.line;
    }
    y + paper.h + 20.0
}

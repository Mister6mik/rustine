//! Le livre ouvert : une page, et la rangée de points qui montre le livre entier.

use std::time::{Duration, Instant};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    text,
    theme::{self, MARGIN, Size},
    widgets::{Phase, Touch},
};
use serde::{Deserialize, Serialize};

use crate::{
    book::{Book, Chapter, Kind},
    layout::{self, Page, SIDE, Setting},
};

const TOP: f32 = 16.0;
const DOTS: u8 = 13;
/// Le doigt peut viser les points d'un peu plus haut.
const REACH: f32 = 12.0;
/// À gauche de cette limite, on recule.
const MIDDLE: f32 = 130.0;
/// Glisser d'autant tourne aussi la page.
const SWIPE: f32 = 40.0;
/// Lettres lues en une minute : au départ, puis les bornes.
pub const SPEED: f32 = 1200.0;
const SPEEDS: (f32, f32) = (400.0, 4000.0);
/// Une page tournée plus vite n'a pas été lue, et plus lentement, on a fait autre chose.
const READ: (Duration, Duration) = (Duration::from_secs(5), Duration::from_mins(4));

/// Un endroit du livre.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Place {
    pub chapter: usize,
    /// Une lettre de ce chapitre. Après la dernière : la dernière page.
    pub letter: usize,
}

/// Le doigt posé sur l'écran.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    Page(Point),
    /// Sur les points : celui qui est visé.
    Dots(u8),
}

/// Ce dont dépend la mise en pages.
type Shape = (usize, Setting, Size);

pub struct Reader {
    pub file: String,
    pub book: Book,
    pub place: Place,
    pub setting: Setting,
    /// Lettres par minute.
    pub speed: f32,
    /// D'où l'on a sauté, et les pages tournées depuis : de quoi revenir.
    from: Option<(Place, u8)>,
    /// Lettres avant chaque chapitre, puis celles de tout le livre.
    starts: Vec<usize>,
    pages: Vec<Page>,
    shape: Option<Shape>,
    /// Lettres d'une page, à peu près.
    capacity: usize,
    hold: Option<(usize, Hold)>,
    /// Où sont les points.
    row: Rect,
    /// Depuis quand cette page est lue.
    since: Instant,
    shown: Option<(Place, Option<u8>)>,
}

impl Reader {
    pub fn new(file: String, book: Book, place: Place, setting: Setting, speed: f32) -> Self {
        let mut starts = vec![0];
        let mut total = 0;
        for chapter in &book.chapters {
            total += chapter.letters();
            starts.push(total);
        }
        let last = book.chapters.len().saturating_sub(1);
        Self {
            file,
            place: if place.chapter > last {
                Place::default()
            } else {
                place
            },
            book,
            setting,
            speed: speed.clamp(SPEEDS.0, SPEEDS.1),
            from: None,
            starts,
            pages: Vec::new(),
            shape: None,
            capacity: 1,
            hold: None,
            row: Rect::default(),
            since: Instant::now(),
            shown: None,
        }
    }

    fn chapter(&self) -> Option<&Chapter> {
        self.book.chapters.get(self.place.chapter)
    }

    /// Le titre du chapitre.
    pub fn title(&self) -> &str {
        self.chapter().map_or("", |chapter| &chapter.title)
    }

    /// Vrai si on peut revenir d'un saut.
    pub fn can_return(&self) -> bool {
        self.from.is_some()
    }

    /// Revient d'où l'on a sauté.
    pub fn go_back(&mut self) {
        if let Some((place, _)) = self.from.take() {
            self.go(place);
        }
    }

    /// Saute ailleurs dans le livre.
    pub fn jump(&mut self, place: Place) {
        if place != self.place {
            self.from = Some((self.from.map_or(self.place, |(from, _)| from), 0));
            self.go(place);
        }
    }

    fn go(&mut self, place: Place) {
        self.place = place;
        self.since = Instant::now();
    }

    /// Oublie le doigt, et le temps passé ailleurs.
    pub fn release(&mut self) {
        self.hold = None;
        self.since = Instant::now();
    }

    /// Rang de la page dans son chapitre.
    fn index(&self) -> usize {
        let after = self
            .pages
            .partition_point(|page| page.start <= self.place.letter);
        after.saturating_sub(1)
    }

    /// Vrai si on a changé de page.
    pub fn touch(&mut self, touch: Touch) -> bool {
        match (touch.phase, self.hold) {
            (Phase::Down, None) => {
                let hold = if touch.at.y > self.row.y - REACH {
                    Hold::Dots(self.aimed(touch.at))
                } else {
                    Hold::Page(touch.at)
                };
                self.hold = Some((touch.finger, hold));
            }
            (Phase::Move, Some((finger, Hold::Dots(_)))) if finger == touch.finger => {
                self.hold = Some((finger, Hold::Dots(self.aimed(touch.at))));
            }
            (Phase::Up, Some((finger, hold))) if finger == touch.finger => {
                self.hold = None;
                let before = self.place;
                match hold {
                    Hold::Dots(dot) if dot != self.dot() => self.jump(self.place_at(dot)),
                    Hold::Dots(_) => {}
                    Hold::Page(start) => {
                        let (x, y) = (touch.at.x - start.x, touch.at.y - start.y);
                        if x.abs() > SWIPE && x.abs() > y.abs() {
                            self.turn(x < 0.0);
                        } else if x.abs().max(y.abs()) <= SWIPE {
                            self.turn(start.x > MIDDLE);
                        }
                    }
                }
                return self.place != before;
            }
            _ => {}
        }
        false
    }

    /// Tourne une page.
    fn turn(&mut self, forward: bool) {
        // Ce chapitre n'est pas encore mis en pages.
        if self
            .shape
            .is_none_or(|(chapter, ..)| chapter != self.place.chapter)
        {
            return;
        }
        let index = self.index();
        let wanted = if forward {
            index.checked_add(1)
        } else {
            index.checked_sub(1)
        };
        let page = wanted.and_then(|index| self.pages.get(index));
        let chapter = self.place.chapter;
        let place = if let Some(page) = page {
            Place {
                chapter,
                letter: page.start,
            }
        } else if forward && chapter + 1 < self.book.chapters.len() {
            Place {
                chapter: chapter + 1,
                letter: 0,
            }
        } else if !forward && let Some(chapter) = chapter.checked_sub(1) {
            Place {
                chapter,
                letter: usize::MAX,
            }
        } else {
            return;
        };
        if forward {
            self.learn(index);
        }
        // Deux pages plus loin, on est bien là où l'on voulait être.
        self.from = self
            .from
            .map(|(from, turns)| (from, turns + 1))
            .filter(|(_, turns)| *turns < 2);
        self.go(place);
    }

    /// Apprend à quelle vitesse la page `index` vient d'être lue.
    fn learn(&mut self, index: usize) {
        let spent = self.since.elapsed();
        let Some(page) = self.pages.get(index) else {
            return;
        };
        let end = self.pages.get(index + 1).map(|page| page.start);
        let end = end.or_else(|| self.chapter().map(Chapter::letters));
        let letters = end.unwrap_or_default().saturating_sub(page.start);
        // Une page presque vide ne dit rien.
        if spent < READ.0 || spent > READ.1 || letters < 200 {
            return;
        }
        let speed = small(letters) / (spent.as_secs_f32() / 60.0);
        let speed = speed.clamp(SPEEDS.0, SPEEDS.1);
        self.speed = self.speed * 0.85 + speed * 0.15;
    }

    /// Lettres avant la page.
    fn read(&self) -> usize {
        let before = self.starts.get(self.place.chapter).copied();
        before.unwrap_or_default().saturating_add(self.place.letter)
    }

    fn total(&self) -> usize {
        self.starts.last().copied().unwrap_or_default().max(1)
    }

    /// Le point de la page affichée.
    fn dot(&self) -> u8 {
        let last = self.place.chapter + 1 == self.book.chapters.len()
            && self.index() + 1 >= self.pages.len();
        if last {
            return DOTS - 1;
        }
        let dot = self.read().min(self.total()) * usize::from(DOTS) / self.total();
        u8::try_from(dot).unwrap_or(u8::MAX).min(DOTS - 1)
    }

    /// Le point sous le doigt.
    fn aimed(&self, point: Point) -> u8 {
        (0..DOTS)
            .min_by(|a, b| {
                let far = |dot: u8| (self.center(dot).x - point.x).abs();
                far(*a).total_cmp(&far(*b))
            })
            .unwrap_or_default()
    }

    fn center(&self, dot: u8) -> Point {
        let step = (self.row.w - 24.0) / f32::from(DOTS - 1);
        at(
            self.row.x + 12.0 + f32::from(dot) * step,
            self.row.center().y,
        )
    }

    /// L'endroit que marque un point : le premier ouvre le livre, le dernier le finit.
    fn place_at(&self, dot: u8) -> Place {
        if dot + 1 == DOTS {
            return Place {
                chapter: self.book.chapters.len().saturating_sub(1),
                letter: usize::MAX,
            };
        }
        // Arrondi vers le haut, pour que la page soit bien celle de ce point.
        let letter = (self.total() * usize::from(dot)).div_ceil(usize::from(DOTS));
        let after = self.starts.partition_point(|start| *start <= letter);
        let chapter = after.saturating_sub(1);
        let start = self.starts.get(chapter).copied().unwrap_or_default();
        Place {
            chapter,
            letter: letter - start,
        }
    }

    /// « Page 12 » : les pages des chapitres d'avant sont estimées, celles d'ici sont comptées.
    fn number(&self) -> usize {
        let before = self.book.chapters.iter().take(self.place.chapter);
        let before = before.map(|chapter| chapter.letters().div_ceil(self.capacity));
        before.sum::<usize>() + self.index() + 1
    }

    /// Ce qui reste avant la fin du chapitre.
    fn left(&self) -> String {
        let letters = self.chapter().map_or(0, Chapter::letters);
        let last = self.index() + 1 >= self.pages.len();
        if last && self.place.chapter + 1 == self.book.chapters.len() {
            return "Dernière page".to_owned();
        }
        let left = letters.saturating_sub(self.place.letter);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "`as` borne la valeur"
        )]
        let minutes = (small(left) / self.speed).round() as u32;
        match minutes {
            0 => "Moins d'une minute".to_owned(),
            1 => "Encore 1 minute".to_owned(),
            2..100 => format!("Encore {minutes} minutes"),
            _ => format!("Encore {} heures", (minutes + 30) / 60),
        }
    }

    /// Refait la mise en pages s'il le faut, et pose l'endroit sur un début de page.
    fn arrange(&mut self, canvas: &mut Canvas, height: f32) {
        let shape = (self.place.chapter, self.setting, canvas.look().size);
        if self.shape != Some(shape) {
            self.shape = Some(shape);
            self.capacity = layout::capacity(canvas, self.setting, height);
            let chapter = self.book.chapters.get(self.place.chapter);
            self.pages = chapter.map_or_else(Vec::new, |chapter| {
                layout::pages(canvas, chapter, self.setting, height)
            });
        }
        let page = self.pages.get(self.index());
        self.place.letter = page.map_or(0, |page| page.start);
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let under = canvas.sized(text::DETAIL);
        let words = canvas.height() - MARGIN - under.line;
        self.row = Rect::new(MARGIN, words - 8.0 - 24.0, WIDTH - 2.0 * MARGIN, 24.0);
        self.arrange(canvas, self.row.y - 12.0 - TOP);
        let aimed = match self.hold {
            Some((_, Hold::Dots(dot))) if dot != self.dot() => Some(dot),
            _ => None,
        };
        let shown = Some((self.place, aimed));
        if !full && self.shown == shown {
            return;
        }
        self.shown = shown;
        canvas.clear(theme::BACKGROUND);
        if let Some(page) = self.pages.get(self.index()) {
            for line in &page.lines {
                let style = self.setting.style(canvas, line.kind);
                canvas.text(at(SIDE, TOP + line.y), style, theme::TEXT, &line.text);
            }
        }
        let here = aimed.unwrap_or_else(|| self.dot());
        for dot in 0..DOTS {
            let (radius, color) = match dot.cmp(&here) {
                std::cmp::Ordering::Less => (6.0, theme::TEXT),
                std::cmp::Ordering::Equal => (12.0, theme::PATCH),
                std::cmp::Ordering::Greater => (6.0, theme::LINE),
            };
            canvas.disc(self.center(dot), radius, color);
        }
        let room = WIDTH - 2.0 * MARGIN;
        if let Some(dot) = aimed {
            // Où l'on arrivera si le doigt se lève.
            let chapter = self.book.chapters.get(self.place_at(dot).chapter);
            let title = chapter.map_or("", |chapter| &chapter.title);
            let title = canvas.shortened(under, title, room);
            canvas.text(at(MARGIN, words), under, theme::TEXT, &title);
            return;
        }
        let page = format!("Page {}", self.number());
        canvas.text(at(MARGIN, words), under, theme::TEXT_SOFT, &page);
        let left = self.left();
        let x = MARGIN + room - canvas.measure(under, &left);
        canvas.text(at(x, words), under, theme::TEXT_SOFT, &left);
    }

    /// Les premiers mots de la page, pour essayer un réglage.
    pub fn excerpt(&self) -> String {
        let page = self.pages.get(self.index());
        let lines = page.into_iter().flat_map(|page| &page.lines);
        let lines = lines.filter(|line| line.kind != Kind::Heading);
        let words: Vec<_> = lines.take(8).map(|line| &*line.text).collect();
        words.join(" ")
    }
}

#[allow(clippy::cast_precision_loss, reason = "une estimation")]
fn small(letters: usize) -> f32 {
    letters as f32
}

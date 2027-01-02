//! Le ruban : les derniers calculs, comme sur une caisse.

use std::{
    fs, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::Clock,
    dialog::{Answer, Dialog},
    file, icons,
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{Kind, TOUCH, Touch},
};

use crate::{line::Line, number::Number, rich};

/// Calculs gardés.
const KEPT: usize = 50;
/// Largeur d'une ligne, sans ses marges.
const ROOM: f32 = WIDTH - 4.0 * MARGIN;

/// Un calcul fini.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Date, en secondes depuis 1970.
    time: i64,
    /// Le calcul, tel que [`Line::shown`] l'écrit.
    pub text: String,
    pub result: Number,
}

/// Les calculs gardés, du plus ancien au plus récent.
#[derive(Debug)]
pub struct Ribbon {
    path: PathBuf,
    entries: Vec<Entry>,
}

impl Ribbon {
    pub fn open(path: PathBuf) -> Self {
        let text = fs::read_to_string(&path).unwrap_or_default();
        let entries = text.lines().filter_map(|line| {
            let mut parts = line.split('\t');
            let (time, result, text) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Entry {
                time: time.parse().ok()?,
                text: text.to_owned(),
                result: Number::parse(result)?,
            })
        });
        let entries = entries.collect();
        Self { path, entries }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn add(&mut self, line: &Line, result: Number) {
        let (time, text) = (now(), line.shown());
        self.entries.push(Entry { time, text, result });
        let extra = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..extra);
        let lines = self.entries.iter().map(|entry| {
            let Entry { time, text, result } = entry;
            format!("{time}\t{}\t{text}\n", result.raw())
        });
        let content: String = lines.collect();
        if let Err(e) = file::replace(&self.path, content.as_bytes()) {
            eprintln!("ruban : {e}");
        }
    }

    fn clear(&mut self) {
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => eprintln!("ruban : {e}"),
            _ => self.entries.clear(),
        }
    }
}

fn now() -> i64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(elapsed.as_secs()).unwrap_or(0)
}

/// Une ligne placée sur la page.
#[derive(Debug)]
struct Row {
    entry: usize,
    place: Rect,
    /// Le calcul, coupé entre deux signes s'il le faut.
    lines: Vec<String>,
    /// Le résultat va dessous, faute de place à côté.
    below: bool,
}

/// L'écran du ruban.
#[derive(Debug, Default)]
pub struct Page {
    scroll: Scroll,
    rows: Vec<Row>,
    /// Hauteur de la page et de la fenêtre, connues au premier dessin.
    height: f32,
    window: Rect,
    dialog: Option<Dialog>,
    shown: Option<(f32, Option<Point>)>,
}

impl Page {
    /// Demande s'il faut tout effacer.
    pub fn ask(&mut self) {
        let erase = Answer::new("Effacer").kind(Kind::Danger).icon(icons::TRASH);
        self.scroll.release();
        self.dialog = Some(Dialog::new(
            "Effacer le ruban ?",
            "Tous les calculs gardés seront perdus.",
            [Answer::new("Annuler"), erase],
        ));
    }

    pub fn is_asking(&self) -> bool {
        self.dialog.is_some()
    }

    /// Ferme la question. L'écran est alors à redessiner.
    pub fn cancel(&mut self) {
        self.dialog = None;
        self.shown = None;
    }

    pub fn release(&mut self) {
        self.scroll.release();
    }

    /// Renvoie le résultat choisi pour continuer.
    pub fn touch(&mut self, touch: Touch, ribbon: &mut Ribbon) -> Option<Number> {
        if let Some(dialog) = &mut self.dialog {
            if let Some(answer) = dialog.touch(touch) {
                if answer == 1 {
                    ribbon.clear();
                }
                self.cancel();
            }
            return None;
        }
        let point = self.scroll.touch(touch, self.window, self.height)?;
        let row = self.rows.iter().find(|row| row.place.contains(point))?;
        Some(ribbon.entries().get(row.entry)?.result)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, ribbon: &Ribbon, full: bool) {
        let state = (self.scroll.offset(), self.scroll.held());
        let full = full || self.shown != Some(state);
        if full {
            self.shown = Some(state);
            canvas.clear(theme::BACKGROUND);
            if ribbon.entries.is_empty() {
                self.rows.clear();
                let middle = canvas.height() / 2.0 - 40.0;
                let title = at(MARGIN, middle);
                canvas.text(title, text::TITLE, theme::TEXT, "Aucun calcul");
                let hint = "Tes calculs s'inscrivent ici quand tu touches « = ».";
                let place = at(MARGIN, middle + 8.0 + canvas.line(text::TITLE));
                let room = WIDTH - 2.0 * MARGIN;
                canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, room);
            } else {
                self.draw_rows(canvas, ribbon);
            }
        }
        if let Some(dialog) = &mut self.dialog {
            dialog.draw(canvas, full);
        }
    }

    fn draw_rows(&mut self, canvas: &mut Canvas, ribbon: &Ribbon) {
        self.window = Rect::new(0.0, 0.0, WIDTH, canvas.height());
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        self.rows.clear();
        let today = now();
        let detail = canvas.line(text::DETAIL);
        let mut y = 8.0;
        let mut end = ribbon.entries.len();
        // Le jour le plus récent en haut. Dans un jour, l'ordre du ruban.
        while let Some(last) = end.checked_sub(1).and_then(|i| ribbon.entries.get(i)) {
            let day = Clock::day(last.time, today);
            let same = |entry: &&Entry| Clock::day(entry.time, today) == day;
            let before = ribbon.entries.iter().take(end).rev();
            let start = end - before.take_while(same).count();
            canvas.text(at(MARGIN, y - offset), text::DETAIL, theme::TEXT_SOFT, &day);
            y += detail + 8.0;
            let first = self.rows.len();
            let top = y;
            for (index, entry) in ribbon.entries.iter().enumerate().take(end).skip(start) {
                let row = Self::place(canvas, index, entry, y);
                y += row.place.h;
                self.rows.push(row);
            }
            let paper = Rect::new(MARGIN, top - offset, WIDTH - 2.0 * MARGIN, y - top);
            canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
            for (number, row) in self.rows.iter().skip(first).enumerate() {
                if let Some(entry) = ribbon.entries.get(row.entry) {
                    let pressed = held.is_some_and(|point| row.place.contains(point));
                    row.draw(canvas, entry, offset, pressed, number > 0);
                }
            }
            y += 16.0;
            end = start;
        }
        let hint = "Touche un calcul pour repartir de son résultat.";
        let room = WIDTH - 2.0 * MARGIN;
        let place = at(MARGIN, y - offset);
        y += canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, room);
        self.height = y + MARGIN;
    }

    fn place(canvas: &mut Canvas, index: usize, entry: &Entry, y: f32) -> Row {
        let result = rich::width(canvas, text::TITLE, &entry.result.shown());
        // Un nombre ne se coupe pas : le plus long doit tenir à côté du résultat.
        let words = entry.text.split(' ');
        let longest = words.map(|word| rich::width(canvas, text::BODY, word));
        let below = ROOM - result - 12.0 < longest.fold(0.0, f32::max);
        let room = if below { ROOM } else { ROOM - result - 12.0 };
        let lines = canvas.wrap(text::BODY, &entry.text, room);
        let mut height: f32 = lines.iter().map(|_| canvas.line(text::BODY)).sum();
        if below {
            height += canvas.line(text::TITLE);
        }
        let height = (height + 20.0).max(TOUCH + 16.0);
        Row {
            entry: index,
            place: Rect::new(MARGIN, y, WIDTH - 2.0 * MARGIN, height),
            lines,
            below,
        }
    }
}

impl Row {
    fn draw(&self, canvas: &mut Canvas, entry: &Entry, offset: f32, pressed: bool, line: bool) {
        let place = Rect {
            y: self.place.y - offset,
            ..self.place
        };
        if line {
            canvas.fill(Rect { h: 1.0, ..place }, theme::LINE);
        }
        let (ink, soft) = if pressed {
            canvas.rounded(place, theme::RADIUS, theme::TEXT);
            (theme::BACKGROUND, theme::BACKGROUND)
        } else {
            (theme::TEXT, theme::TEXT_SOFT)
        };
        let (body, title) = (canvas.line(text::BODY), canvas.line(text::TITLE));
        let lines: f32 = self.lines.iter().map(|_| body).sum();
        let result = entry.result.shown();
        let x = place.x + place.w - MARGIN - rich::width(canvas, text::TITLE, &result);
        let (mut y, figure) = if self.below {
            let y = place.y + (place.h - lines - title) / 2.0;
            (y, y + lines)
        } else {
            let middle = place.y + place.h / 2.0;
            (middle - lines / 2.0, middle - title / 2.0)
        };
        for text in &self.lines {
            rich::draw(canvas, at(place.x + MARGIN, y), text::BODY, soft, text);
            y += body;
        }
        rich::draw(canvas, at(x, figure), text::TITLE, ink, &result);
    }
}

#[cfg(test)]
impl Ribbon {
    /// Glisse au début un calcul fait la veille.
    pub fn add_yesterday(&mut self, text: &str, result: &str) {
        let entry = Entry {
            time: now() - 86_400,
            text: text.to_owned(),
            result: Number::parse(result).unwrap_or(Number::ZERO),
        };
        self.entries.insert(0, entry);
    }
}

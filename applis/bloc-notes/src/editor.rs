//! La page d'écriture.

use std::{
    io,
    ops::Range,
    time::{Duration, Instant},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    dialog::{Answer, Dialog},
    keyboard::{self, Keyboard},
    text::{self, BODY},
    theme::{self, MARGIN},
    widgets::{Kind, Phase, Touch},
};

use crate::store::{LIMIT, Store};

const TOP: f32 = 8.0;
/// La note est enregistrée après ce temps sans frappe.
const PAUSE: Duration = Duration::from_secs(2);
/// Le doigt peut trembler d'autant sans faire défiler.
const SLACK: f32 = 8.0;

/// Une ligne affichée.
#[derive(Debug)]
struct Row {
    /// Ses octets dans le texte, sans le retour à la ligne.
    bytes: Range<usize>,
    /// Place de chaque caractère, et de la fin : (octet, position).
    stops: Vec<(usize, f32)>,
}

/// Doigt posé sur le texte.
#[derive(Clone, Copy, Debug)]
struct Drag {
    finger: usize,
    start: f32,
    offset: f32,
    moved: bool,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "chacun dit ce qu'il reste à refaire, sans lien avec les autres"
)]
pub struct Editor {
    name: String,
    text: String,
    /// Octet devant lequel on écrit.
    cursor: usize,
    /// Moment de l'enregistrement, si le texte a changé.
    save_at: Option<Instant>,
    /// Dernier échec d'enregistrement.
    error: Option<String>,
    rows: Vec<Row>,
    /// Hauteur d'une ligne, connue au premier dessin.
    line: f32,
    /// Le texte a changé depuis le calcul des lignes.
    stale: bool,
    offset: f32,
    /// Le curseur doit être visible au prochain dessin.
    follow: bool,
    drag: Option<Drag>,
    keyboard: Keyboard,
    keyboard_changed: bool,
    dialog: Option<Dialog>,
    changed: bool,
    redraw: bool,
    /// Bas de la page, et haut du clavier ou du dialogue.
    bottom: f32,
}

impl Editor {
    pub fn new(name: String, text: String) -> Self {
        Self {
            name,
            cursor: text.len(),
            text,
            save_at: None,
            error: None,
            rows: Vec::new(),
            line: BODY.line,
            stale: true,
            offset: 0.0,
            follow: true,
            drag: None,
            keyboard: Keyboard::prose(),
            keyboard_changed: false,
            dialog: None,
            changed: true,
            redraw: true,
            bottom: f32::MAX,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_asking(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn is_unsaved(&self) -> bool {
        self.save_at.is_some()
    }

    /// Demande s'il faut effacer la note.
    pub fn ask(&mut self) {
        self.release();
        self.dialog = Some(Dialog::new(
            "Effacer cette note ?",
            "Tu ne pourras pas la récupérer.",
            [
                Answer::new("Annuler"),
                Answer::new("Effacer").kind(Kind::Danger),
            ],
        ));
        self.redraw = true;
    }

    pub fn cancel(&mut self) {
        self.dialog = None;
        self.follow = true;
        self.redraw = true;
    }

    /// La note vient d'être effacée : il n'y a plus rien à enregistrer.
    pub fn forget(&mut self) {
        self.save_at = None;
    }

    /// Oublie les doigts posés.
    pub fn release(&mut self) {
        self.drag = None;
        self.keyboard.release();
        self.keyboard_changed = true;
    }

    pub fn report(&mut self, error: &io::Error) {
        eprintln!("{} : {error}", self.name);
        self.error = Some(format!("Pas enregistré : {error}"));
        self.changed = true;
    }

    /// Enregistre si le texte a changé. Une note vide est effacée.
    pub fn save(&mut self, store: &Store) {
        if self.save_at.is_none() {
            return;
        }
        let saved = if self.text.trim().is_empty() {
            store.erase(&self.name)
        } else {
            store.write(&self.name, &self.text)
        };
        match saved {
            Ok(()) => {
                self.save_at = None;
                self.changed |= self.error.take().is_some();
            }
            Err(e) => {
                self.save_at = Some(Instant::now() + 5 * PAUSE);
                self.report(&e);
            }
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.save_at
            .into_iter()
            .chain(self.keyboard.deadline())
            .min()
    }

    pub fn tick(&mut self, store: &Store) {
        let keys = self.keyboard.tick();
        self.type_keys(&keys);
        if self.save_at.is_some_and(|when| when <= Instant::now()) {
            self.save(store);
        }
    }

    /// Traite un toucher. Renvoie vrai si l'effacement est confirmé.
    pub fn touch(&mut self, touch: Touch) -> bool {
        if let Some(dialog) = &mut self.dialog {
            self.changed = true;
            match dialog.touch(touch) {
                Some(1) => return true,
                Some(_) => self.cancel(),
                None => {}
            }
            return false;
        }
        let on_text = self.drag.is_some_and(|drag| drag.finger == touch.finger)
            || (touch.phase == Phase::Down && touch.at.y < self.bottom);
        if on_text {
            self.touch_text(touch);
        } else {
            let keys = self.keyboard.handle(touch, self.bottom);
            self.keyboard_changed |= touch.phase != Phase::Move;
            self.type_keys(&keys);
        }
        false
    }

    /// Un glissement fait défiler, un appui place le curseur.
    fn touch_text(&mut self, touch: Touch) {
        match (touch.phase, self.drag) {
            (Phase::Down, None) => {
                self.drag = Some(Drag {
                    finger: touch.finger,
                    start: touch.at.y,
                    offset: self.offset,
                    moved: false,
                });
            }
            (Phase::Move, Some(mut drag)) => {
                let distance = touch.at.y - drag.start;
                drag.moved |= distance.abs() > SLACK;
                self.drag = Some(drag);
                if drag.moved {
                    self.offset = drag.offset - distance;
                    self.changed = true;
                }
            }
            (Phase::Up, Some(drag)) => {
                self.drag = None;
                if !drag.moved {
                    self.place_cursor(touch.at);
                }
            }
            _ => {}
        }
    }

    fn place_cursor(&mut self, point: Point) {
        let mut bottom = TOP - self.offset;
        let row = self.rows.iter().find(|_| {
            bottom += self.line;
            point.y < bottom
        });
        let Some(row) = row.or(self.rows.last()) else {
            return;
        };
        let distance = |x: f32| (x + MARGIN - point.x).abs();
        let nearest = row
            .stops
            .iter()
            .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)));
        self.cursor = nearest.map_or(row.bytes.end, |(byte, _)| *byte);
        self.follow = true;
        self.changed = true;
    }

    /// Applique ce que le clavier envoie.
    fn type_keys(&mut self, keys: &[u8]) {
        let Ok(keys) = str::from_utf8(keys) else {
            return;
        };
        for key in keys.chars() {
            match key {
                '\x7f' => {
                    let before = self
                        .text
                        .get(..self.cursor)
                        .and_then(|t| t.chars().next_back());
                    let Some(last) = before else { continue };
                    self.cursor -= last.len_utf8();
                    self.text.remove(self.cursor);
                }
                '\r' => self.insert('\n'),
                key if key.is_control() => continue,
                key => self.insert(key),
            }
            self.save_at = Some(Instant::now() + PAUSE);
            self.stale = true;
            self.follow = true;
            self.changed = true;
        }
    }

    fn insert(&mut self, key: char) {
        if self.text.len() < LIMIT {
            self.text.insert(self.cursor, key);
            self.cursor += key.len_utf8();
        }
    }

    /// Ligne et position du curseur.
    fn cursor_place(&self) -> Option<(usize, f32)> {
        // À la coupure d'une ligne trop longue, le curseur est au début de la suivante.
        let row = self
            .rows
            .iter()
            .rposition(|row| row.bytes.start <= self.cursor)?;
        let stops = &self.rows.get(row)?.stops;
        let stop = stops.iter().rfind(|(byte, _)| *byte <= self.cursor)?;
        Some((row, stop.1))
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full || std::mem::take(&mut self.redraw);
        let under = match &self.dialog {
            Some(dialog) => dialog.height(canvas),
            None => keyboard::HEIGHT,
        };
        // La taille du texte a pu changer.
        self.stale |= full;
        self.bottom = canvas.height() - under;
        if full || std::mem::take(&mut self.changed) {
            self.draw_text(canvas);
        }
        if let Some(dialog) = &mut self.dialog {
            dialog.draw(canvas, full);
        } else if full || self.keyboard_changed {
            self.keyboard.draw(canvas, self.bottom);
        }
        self.keyboard_changed = false;
    }

    fn draw_text(&mut self, canvas: &mut Canvas) {
        if std::mem::take(&mut self.stale) {
            self.rows = wrap(canvas, &self.text);
        }
        let line = canvas.line(BODY);
        self.line = line;
        let cursor = self.cursor_place();
        let height: f32 = self.rows.iter().map(|_| line).sum();
        if std::mem::take(&mut self.follow)
            && let Some((row, _)) = cursor
        {
            let y: f32 = self.rows.iter().take(row).map(|_| line).sum();
            let lowest = y + line + 2.0 * TOP - self.bottom;
            self.offset = self.offset.clamp(lowest.max(0.0).min(y), y);
        }
        let most = (height + 2.0 * TOP - self.bottom).max(0.0);
        self.offset = self.offset.clamp(0.0, most);

        canvas.fill(Rect::new(0.0, 0.0, WIDTH, self.bottom), theme::BACKGROUND);
        canvas.clipped(0.0, self.bottom, |canvas| {
            let mut y = TOP - self.offset;
            for (index, row) in self.rows.iter().enumerate() {
                if y > -line && y < self.bottom {
                    let text = self.text.get(row.bytes.clone()).unwrap_or_default();
                    canvas.text(at(MARGIN, y), BODY, theme::TEXT, text);
                    if let Some((_, x)) = cursor.filter(|(row, _)| *row == index)
                        && self.dialog.is_none()
                    {
                        let x = MARGIN + x;
                        canvas.fill(Rect::new(x, y + 2.0, 2.0, line - 4.0), theme::PATCH);
                        canvas.disc(at(x + 1.0, y + 1.0), 5.0, theme::PATCH);
                    }
                }
                y += line;
            }
            if let Some(error) = &self.error {
                let high = canvas.line(text::DETAIL) + 8.0;
                let band = Rect::new(0.0, self.bottom - high, WIDTH, high);
                canvas.fill(band, theme::BACKGROUND);
                let place = at(MARGIN, band.y + 4.0);
                let style = canvas.fitted(text::DETAIL, error, WIDTH - 2.0 * MARGIN);
                canvas.text(place, style, theme::DANGER, error);
            }
        });
    }
}

/// Coupe le texte en lignes, entre deux mots si possible.
fn wrap(canvas: &mut Canvas, text: &str) -> Vec<Row> {
    let width = WIDTH - 2.0 * MARGIN;
    let mut rows = Vec::new();
    let mut start = 0;
    for paragraph in text.split('\n') {
        let end = start + paragraph.len();
        let (mut row_start, mut x) = (start, 0.0);
        let mut stops: Vec<(usize, f32)> = Vec::new();
        // Début du mot en cours, s'il n'est pas le premier de la ligne.
        let mut word = None;
        for (index, c) in paragraph.char_indices() {
            let byte = start + index;
            let mut buffer = [0; 4];
            let advance = canvas.measure(BODY, c.encode_utf8(&mut buffer));
            // Une espace peut dépasser : on ne la voit pas.
            if x + advance > width && c != ' ' && byte > row_start {
                let cut = word.unwrap_or(byte);
                let moved = stops.iter().position(|(stop, _)| *stop >= cut);
                let moved = stops.split_off(moved.unwrap_or(stops.len()));
                let shift = moved.first().map_or(x, |(_, x)| *x);
                stops.push((cut, shift));
                rows.push(Row {
                    bytes: row_start..cut,
                    stops,
                });
                stops = moved.iter().map(|(stop, x)| (*stop, x - shift)).collect();
                x -= shift;
                (row_start, word) = (cut, None);
            }
            stops.push((byte, x));
            x += advance;
            if c == ' ' {
                word = Some(byte + 1);
            }
        }
        stops.push((end, x));
        rows.push(Row {
            bytes: row_start..end,
            stops,
        });
        start = end + 1;
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Result<Vec<&str>, &'static str> {
        let mut canvas = Canvas::new(720, 1384)?;
        let rows = wrap(&mut canvas, text);
        for row in &rows {
            let (first, last) = (row.stops.first(), row.stops.last());
            assert_eq!(first.map(|(byte, _)| *byte), Some(row.bytes.start));
            assert_eq!(last.map(|(byte, _)| *byte), Some(row.bytes.end));
            assert!(
                row.stops.is_sorted_by(|a, b| a.0 < b.0 && a.1 <= b.1),
                "{row:?}"
            );
        }
        Ok(rows
            .iter()
            .filter_map(|row| text.get(row.bytes.clone()))
            .collect())
    }

    #[test]
    fn wraps_between_words_and_keeps_every_character() -> Result<(), &'static str> {
        assert_eq!(lines("")?, [""]);
        assert_eq!(lines("a\n\nb\n")?, ["a", "", "b", ""]);
        let sentence = "Un thème Jour pour la terrasse, avec des couleurs très claires.";
        let cut = lines(sentence)?;
        assert_eq!(cut.concat(), sentence);
        assert!(cut.len() == 2 && cut.first().is_some_and(|line| line.ends_with(' ')));
        let word = "é".repeat(100);
        let cut = lines(&word)?;
        assert!(cut.len() > 2 && cut.concat() == word);
        Ok(())
    }

    #[test]
    fn edits_in_the_middle_of_accents() {
        let mut editor = Editor::new("note-1".into(), "éà".into());
        editor.cursor = "é".len();
        editor.type_keys("ç\r".as_bytes());
        assert_eq!(editor.text, "éç\nà");
        editor.type_keys(b"\x7f\x7f\x7f\x7f");
        assert_eq!((editor.text.as_str(), editor.cursor), ("à", 0));
        assert!(editor.is_unsaved());
    }

    #[test]
    fn the_cursor_follows_the_finger_and_stays_visible() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1384)?;
        let mut editor = Editor::new("note-1".into(), "ligne\n".repeat(60));
        editor.draw(&mut canvas, true);
        let (row, _) = editor.cursor_place().ok_or("pas de curseur")?;
        assert_eq!(row, 60);
        assert!(editor.offset > 0.0);
        // Un appui loin à droite de la première ligne visible va à sa fin.
        editor.place_cursor(at(350.0, 20.0));
        editor.type_keys(b"x");
        assert!(editor.text.contains("lignex\n"));
        Ok(())
    }
}

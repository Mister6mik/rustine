//! Applis en mode texte : le terminal et le journal.

use std::{os::fd::BorrowedFd, time::Instant};

use crate::{
    app::{App, Request, TOP},
    grid::{Cell, Grid},
    log::log,
    phone::Phone,
    process::Process,
};
use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    keyboard::{self, Keyboard},
    protocol::{Activity, Needs},
    text::{self, Style},
    theme::{self, Look, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

/// Largeur d'un caractère, par rapport à sa hauteur.
const COLUMN: f32 = 0.632;
/// Espace au-dessus et au-dessous du texte.
const PADDING: f32 = 8.0;
/// Hauteur de l'écran tant qu'elle n'est pas connue.
const HEIGHT: f32 = 780.0;
/// Sortie traitée avant de redessiner, pour qu'un programme bavard ne fige pas l'écran.
const BATCH: usize = 64 * 1024;

/// La dernière partie du journal, puis ce qui s'y ajoute. Sans `/data`, celui du noyau.
const JOURNAL: &str = "
if [ -f /data/journal.txt ]; then exec tail -n 500 -f /data/journal.txt; fi
dmesg | tail -n 500
exec tail -f /dev/null
";

/// Ce qui est affiché, pour ne redessiner que les lignes qui changent.
#[derive(Default)]
struct Shown {
    lines: Vec<Vec<Cell>>,
    cursor: Option<(usize, usize)>,
}

/// Un programme en mode texte.
pub struct Terminal {
    name: &'static str,
    icon: Icon,
    arguments: &'static [&'static str],
    /// Absent pour un programme qu'on ne fait que lire.
    keyboard: Option<Keyboard>,
    keyboard_changed: bool,
    grid: Grid,
    /// Style du texte, à la taille choisie pour le téléphone.
    style: Style,
    process: Option<Process>,
    /// Nombre de lignes remontées dans l'historique.
    back: usize,
    /// Doigt qui fait défiler : son numéro, son départ, et `back` à ce moment.
    drag: Option<(usize, f32, usize)>,
    shown: Shown,
    /// Bouton « Revenir à la fin », affiché quand on est remonté.
    end: Rect,
    press: Press,
    /// Ce bouton est affiché, et pressé.
    end_shown: Option<bool>,
    /// Haut du clavier, connu au premier dessin.
    keyboard_top: f32,
    /// Le programme s'est arrêté : il n'y a plus rien à montrer.
    ended: bool,
}

impl Terminal {
    pub fn shell() -> Self {
        let keyboard = Some(Keyboard::default());
        Self::new("Terminal", icons::TERMINAL, &["-l"], keyboard)
    }

    pub fn journal() -> Self {
        Self::new("Journal", icons::JOURNAL, &["-c", JOURNAL], None)
    }

    fn new(
        name: &'static str,
        icon: Icon,
        arguments: &'static [&'static str],
        keyboard: Option<Keyboard>,
    ) -> Self {
        let (rows, columns) = dimensions(HEIGHT, text::TERMINAL, keyboard.is_some());
        Self {
            name,
            icon,
            arguments,
            keyboard,
            keyboard_changed: false,
            grid: Grid::new(rows, columns),
            style: text::TERMINAL,
            process: None,
            back: 0,
            drag: None,
            shown: Shown::default(),
            end: Rect::default(),
            press: Press::default(),
            end_shown: None,
            keyboard_top: f32::MAX,
            ended: false,
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            // Taper ramène à la dernière ligne.
            self.back = 0;
            if let Some(process) = &mut self.process {
                process.write(bytes);
            }
        }
    }

    fn scroll(&mut self, touch: Touch) {
        match (touch.phase, self.drag) {
            (Phase::Down, None) => self.drag = Some((touch.finger, touch.at.y, self.back)),
            (Phase::Move, Some((finger, start, back))) if finger == touch.finger => {
                // Le doigt reste loin de dépasser ce que tient un entier.
                #[allow(clippy::cast_possible_truncation)]
                let lines = ((touch.at.y - start) / self.style.line) as isize;
                self.back = back.saturating_add_signed(lines).min(self.grid.history());
            }
            (Phase::Up, Some((finger, ..))) if finger == touch.finger => self.drag = None,
            _ => {}
        }
    }

    #[cfg(test)]
    pub fn feed(&mut self, text: &str) {
        self.grid.feed(text.as_bytes());
    }
}

impl App for Terminal {
    fn name(&self) -> &str {
        self.name
    }

    /// Le journal s'ouvre depuis la version de Rustine.
    fn is_listed(&self) -> bool {
        self.name != "Journal"
    }

    fn icon(&self) -> Icon {
        self.icon.clone()
    }

    fn is_running(&self) -> bool {
        self.process.is_some()
    }

    fn activity(&self) -> Option<Activity> {
        let busy = self.keyboard.is_some() && self.process.as_ref()?.is_busy();
        busy.then(|| Activity {
            name: self.name.to_owned(),
            detail: "Une commande est en cours".to_owned(),
            loss: "Les commandes en cours seront arrêtées.".to_owned(),
        })
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: self.keyboard.is_some(),
            ..Needs::default()
        }
    }

    fn quit(&mut self) {
        self.process = None;
    }

    fn set_look(&mut self, look: Look, height: f32) {
        let style = text::TERMINAL.grown(look.size.factor());
        let (rows, columns) = dimensions(height, style, self.keyboard.is_some());
        self.style = style;
        if (rows, columns) == (self.grid.rows(), self.grid.columns()) {
            return;
        }
        self.grid.resize(rows, columns);
        self.back = 0;
        self.drag = None;
        if let Some(process) = &self.process
            && let Err(e) = process.resize(rows, columns)
        {
            log(&format!("{} : {e}", self.name));
        }
    }

    fn open(&mut self) {
        if self.process.is_some() {
            return;
        }
        self.grid = Grid::new(self.grid.rows(), self.grid.columns());
        self.back = 0;
        match Process::shell(self.arguments, self.grid.rows(), self.grid.columns()) {
            Ok(process) => self.process = Some(process),
            Err(e) => {
                log(&format!("{} : {e}", self.name));
                let message = format!("Le programme n'a pas démarré.\r\n{e}");
                self.grid.feed(message.as_bytes());
            }
        }
    }

    fn close(&mut self) {
        self.drag = None;
        if let Some(keyboard) = &mut self.keyboard {
            // Le shell continue, avec ses programmes.
            keyboard.release();
        } else {
            // Rien à garder : le journal sera relu à la prochaine ouverture.
            self.process = None;
        }
    }

    fn touch(&mut self, touch: Touch, _phone: &mut Phone) {
        let top = self.keyboard_top;
        if self.press.handle(touch, &[self.end]).is_some() {
            self.back = 0;
            return;
        }
        if self.press.current().is_some() {
            return;
        }
        let scrolling = self.drag.is_some_and(|(finger, ..)| finger == touch.finger);
        match &mut self.keyboard {
            Some(keyboard) if !scrolling && (touch.at.y >= top || touch.phase != Phase::Down) => {
                let bytes = keyboard.handle(touch, top);
                self.keyboard_changed |= touch.phase != Phase::Move;
                self.send(&bytes);
            }
            _ => self.scroll(touch),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, _phone: &Phone, full: bool) {
        if full {
            self.shown = Shown::default();
        }
        let back = self.back.min(self.grid.history());
        let wanted = (back > 0).then(|| self.press.current().is_some());
        let button_changed = full || wanted != self.end_shown;
        if button_changed {
            // Le texte sous le bouton est à refaire.
            self.shown = Shown::default();
            self.end = Rect::default();
        }
        let cursor = self
            .grid
            .cursor()
            .filter(|_| back == 0 && self.keyboard.is_some());
        let mut y = TOP + PADDING;
        for (row, line) in self.grid.view(back).enumerate() {
            let here = cursor.filter(|(r, _)| *r == row).map(|(_, column)| column);
            let before = self.shown.cursor.filter(|(r, _)| *r == row);
            if self.shown.lines.get(row).map(Vec::as_slice) != Some(line)
                || before.map(|(_, column)| column) != here
            {
                draw_line(canvas, self.style, y, line, here);
            }
            y += self.style.line;
        }
        self.shown.lines = self.grid.view(back).map(<[_]>::to_vec).collect();
        self.shown.cursor = cursor;

        self.keyboard_top = canvas.height()
            - if self.keyboard.is_some() {
                keyboard::HEIGHT
            } else {
                0.0
            };
        self.end_shown = wanted;
        if let Some(pressed) = wanted {
            let bottom = self.keyboard_top;
            let button = bottom - MARGIN - TOUCH;
            // La bande commence entre deux lignes, pour n'en couper aucune.
            let line = self.style.line;
            let start = TOP + PADDING;
            let band = start + ((button - 8.0 - start) / line).floor() * line;
            let band = Rect::new(0.0, band, WIDTH, bottom - band);
            canvas.fill(band, theme::BACKGROUND);
            self.end = Rect::new(MARGIN, button, WIDTH - 2.0 * MARGIN, TOUCH);
            let (icon, label) = (Some(icons::DOWN), "Revenir à la fin");
            widgets::button(canvas, self.end, Kind::Secondary, icon, label, pressed);
        }
        if let Some(keyboard) = &self.keyboard
            && (full || self.keyboard_changed)
        {
            keyboard.draw(canvas, self.keyboard_top);
        }
        self.keyboard_changed = false;
    }

    fn deadline(&self) -> Option<Instant> {
        self.keyboard.as_ref()?.deadline()
    }

    fn tick(&mut self) {
        if let Some(keyboard) = &mut self.keyboard {
            let bytes = keyboard.tick();
            self.send(&bytes);
        }
    }

    fn take_requests(&mut self) -> Vec<Request> {
        let ended = std::mem::take(&mut self.ended);
        ended.then_some(Request::Home).into_iter().collect()
    }

    fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.process.as_ref().map(Process::descriptor)
    }

    fn read(&mut self) {
        let Some(process) = &mut self.process else {
            return;
        };
        let mut buffer = [0; 4096];
        let mut total = 0;
        while total < BATCH {
            match process.read(&mut buffer) {
                Ok(Some(length)) => {
                    self.grid.feed(buffer.get(..length).unwrap_or_default());
                    total += length;
                }
                Ok(None) => break,
                // Le programme est terminé : le noyau répond alors par une erreur.
                Err(_) => {
                    self.process = None;
                    self.ended = true;
                    return;
                }
            }
        }
        let replies = self.grid.take_replies();
        process.write(&replies);
    }
}

/// Lignes et colonnes qui tiennent dans la zone de l'appli.
fn dimensions(height: f32, style: Style, keyboard: bool) -> (usize, usize) {
    let under = if keyboard { keyboard::HEIGHT } else { 0.0 };
    let rows = (height - TOP - under - 2.0 * PADDING) / style.line;
    let columns = (WIDTH - 2.0 * MARGIN) / (COLUMN * style.size);
    // Quelques dizaines : rien n'est perdu, et `as` ramène un nombre négatif à zéro.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (rows as usize, columns as usize)
}

fn draw_line(canvas: &mut Canvas, style: Style, y: f32, line: &[Cell], cursor: Option<usize>) {
    let (high, wide) = (style.line, COLUMN * style.size);
    canvas.fill(Rect::new(0.0, y, WIDTH, high), theme::BACKGROUND);
    let mut x = MARGIN;
    for (column, cell) in line.iter().enumerate() {
        if cell.paper != theme::BACKGROUND {
            canvas.fill(Rect::new(x, y, wide, high), cell.paper);
        }
        let mut ink = cell.ink;
        if cursor == Some(column) {
            canvas.disc(
                at(x + wide / 2.0, y + high / 2.0),
                wide * 0.565,
                theme::PATCH,
            );
            ink = theme::ON_PATCH;
        }
        if cell.character != ' ' {
            let mut buffer = [0; 4];
            let character = cell.character.encode_utf8(&mut buffer);
            canvas.text(at(x, y), style, ink, character);
        }
        x += wide;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn larger_text_leaves_fewer_rows_and_columns() {
        let size = |factor, keyboard| dimensions(780.0, text::TERMINAL.grown(factor), keyboard);
        assert_eq!((size(1.0, true), size(1.0, false)), ((20, 37), (33, 37)));
        assert_eq!((size(1.5, true), size(1.5, false)), ((13, 24), (22, 24)));
    }
}

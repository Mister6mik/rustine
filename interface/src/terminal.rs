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
    text,
    theme::{self, MARGIN},
    widgets::{Phase, Touch},
};

/// Hauteur d'une ligne et largeur d'un caractère.
const LINE: f32 = text::TERMINAL.line;
const COLUMN: f32 = 0.632 * text::TERMINAL.size;
const COLUMNS: usize = 37;
const PADDING: f32 = 8.0;
/// Lignes au-dessus du clavier, et sur tout l'écran.
const ROWS_WITH_KEYBOARD: usize = 20;
const ROWS: usize = 33;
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
    process: Option<Process>,
    /// Nombre de lignes remontées dans l'historique.
    back: usize,
    /// Doigt qui fait défiler : son numéro, son départ, et `back` à ce moment.
    drag: Option<(usize, f32, usize)>,
    shown: Shown,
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
        let rows = if keyboard.is_some() {
            ROWS_WITH_KEYBOARD
        } else {
            ROWS
        };
        Self {
            name,
            icon,
            arguments,
            keyboard,
            keyboard_changed: false,
            grid: Grid::new(rows, COLUMNS),
            process: None,
            back: 0,
            drag: None,
            shown: Shown::default(),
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
                let lines = ((touch.at.y - start) / LINE) as isize;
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

    fn icon(&self) -> Icon {
        self.icon.clone()
    }

    fn is_running(&self) -> bool {
        self.process.is_some()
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
                draw_line(canvas, y, line, here);
            }
            y += LINE;
        }
        self.shown.lines = self.grid.view(back).map(<[_]>::to_vec).collect();
        self.shown.cursor = cursor;

        self.keyboard_top = canvas.height() - keyboard::HEIGHT;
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

fn draw_line(canvas: &mut Canvas, y: f32, line: &[Cell], cursor: Option<usize>) {
    canvas.fill(Rect::new(0.0, y, WIDTH, LINE), theme::BACKGROUND);
    let mut x = MARGIN;
    for (column, cell) in line.iter().enumerate() {
        if cell.paper != theme::BACKGROUND {
            canvas.fill(Rect::new(x, y, COLUMN, LINE), cell.paper);
        }
        let mut ink = cell.ink;
        if cursor == Some(column) {
            canvas.disc(at(x + COLUMN / 2.0, y + 10.0), 5.0, theme::PATCH);
            ink = theme::ON_PATCH;
        }
        if cell.character != ' ' {
            let mut buffer = [0; 4];
            let character = cell.character.encode_utf8(&mut buffer);
            canvas.text(at(x, y), text::TERMINAL, ink, character);
        }
        x += COLUMN;
    }
}

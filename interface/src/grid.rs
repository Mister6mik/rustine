//! Émulateur de terminal : transforme la sortie d'un programme en grille de caractères.
//!
//! Il comprend ce que `BusyBox` emploie (`TERM=linux`) : déplacements, effacements, zone de
//! défilement, couleurs et second écran (`vi`, `less`). Le reste est ignoré.

use std::collections::VecDeque;

use vte::{Params, Parser, Perform};

use appli::theme::{
    BACKGROUND, Color, DANGER, GLUE, OUTLINE, SURFACE_HIGH, TEXT, TEXT_SOFT, VALVE,
};

/// Lignes gardées une fois sorties de l'écran.
const HISTORY: usize = 1000;
/// Réponses gardées pour le programme. Au-delà, il ne les lit pas.
const REPLIES: usize = 256;
/// Couleurs 0 à 7 des programmes, prises dans le thème. L'orange reste réservé à l'actif.
const PALETTE: [Color; 8] = [SURFACE_HIGH, DANGER, GLUE, GLUE, VALVE, DANGER, VALVE, TEXT];

/// Une case de la grille.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub character: char,
    pub ink: Color,
    pub paper: Color,
}

const BLANK: Cell = Cell {
    character: ' ',
    ink: TEXT,
    paper: BACKGROUND,
};

type Row = Vec<Cell>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Cursor {
    row: usize,
    column: usize,
    /// La dernière colonne est écrite : le prochain caractère ira à la ligne.
    full: bool,
}

/// Un terminal de taille fixe.
pub struct Grid {
    parser: Parser,
    screen: Screen,
}

struct Screen {
    rows: usize,
    columns: usize,
    lines: Vec<Row>,
    history: VecDeque<Row>,
    cursor: Cursor,
    cursor_visible: bool,
    saved_cursor: Cursor,
    /// Écran principal, pendant qu'un programme utilise le second.
    main: Option<(Vec<Row>, Cursor)>,
    /// Zone de défilement : première et dernière ligne.
    region: (usize, usize),
    ink: Color,
    paper: Color,
    reverse: bool,
    wrap: bool,
    replies: Vec<u8>,
}

impl Grid {
    /// Grille vide. Les deux dimensions valent au moins 1.
    pub fn new(rows: usize, columns: usize) -> Self {
        let (rows, columns) = (rows.max(1), columns.max(1));
        Self {
            parser: Parser::new(),
            screen: Screen {
                rows,
                columns,
                lines: vec![vec![BLANK; columns]; rows],
                history: VecDeque::new(),
                cursor: Cursor::default(),
                cursor_visible: true,
                saved_cursor: Cursor::default(),
                main: None,
                region: (0, rows - 1),
                ink: TEXT,
                paper: BACKGROUND,
                reverse: false,
                wrap: true,
                replies: Vec::new(),
            },
        }
    }

    pub fn rows(&self) -> usize {
        self.screen.rows
    }

    pub fn columns(&self) -> usize {
        self.screen.columns
    }

    /// Change de taille en gardant ce qui est écrit. Une ligne trop longue est coupée.
    pub fn resize(&mut self, rows: usize, columns: usize) {
        let (rows, columns) = (rows.max(1), columns.max(1));
        let screen = &mut self.screen;
        let fit = |lines: &mut Vec<Row>, cursor: &mut Cursor| {
            for line in lines.iter_mut() {
                line.resize(columns, BLANK);
            }
            // Le curseur reste visible : ce qui est au-dessus part d'abord.
            let above = (cursor.row + 1).saturating_sub(rows).min(lines.len());
            let gone: Vec<Row> = lines.drain(..above).collect();
            lines.resize(rows, vec![BLANK; columns]);
            cursor.row = cursor.row.saturating_sub(above).min(rows - 1);
            cursor.column = cursor.column.min(columns - 1);
            cursor.full = false;
            gone
        };
        let gone = fit(&mut screen.lines, &mut screen.cursor);
        if let Some((lines, cursor)) = &mut screen.main {
            fit(lines, cursor);
        } else {
            screen.history.extend(gone);
            let extra = screen.history.len().saturating_sub(HISTORY);
            screen.history.drain(..extra);
        }
        screen.saved_cursor = Cursor::default();
        screen.region = (0, rows - 1);
        (screen.rows, screen.columns) = (rows, columns);
    }

    /// Traite la sortie du programme.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.screen, bytes);
    }

    /// Réponses à envoyer au programme, s'il a interrogé le terminal.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.screen.replies)
    }

    /// Nombre de lignes au-dessus de l'écran.
    pub fn history(&self) -> usize {
        // Un programme plein écran n'a pas d'historique.
        if self.screen.main.is_some() {
            0
        } else {
            self.screen.history.len()
        }
    }

    /// Lignes visibles quand on est remonté de `back` lignes.
    pub fn view(&self, back: usize) -> impl Iterator<Item = &[Cell]> {
        let history = self.history();
        let hidden = self.screen.history.len() - history;
        let first = history - back.min(history);
        self.screen
            .history
            .iter()
            .skip(hidden)
            .chain(&self.screen.lines)
            .skip(first)
            .take(self.screen.rows)
            .map(Vec::as_slice)
    }

    /// Ligne et colonne du curseur, s'il est visible.
    pub fn cursor(&self) -> Option<(usize, usize)> {
        let cursor = self.screen.cursor;
        self.screen
            .cursor_visible
            .then_some((cursor.row, cursor.column))
    }
}

impl Screen {
    fn blank(&self) -> Cell {
        Cell {
            paper: self.paper,
            ..BLANK
        }
    }

    fn move_to(&mut self, row: usize, column: usize) {
        self.cursor = Cursor {
            row: row.min(self.rows - 1),
            column: column.min(self.columns - 1),
            full: false,
        };
    }

    fn line_feed(&mut self) {
        self.cursor.full = false;
        if self.cursor.row == self.region.1 {
            self.scroll_up(self.region.0, 1);
        } else {
            self.cursor.row = (self.cursor.row + 1).min(self.rows - 1);
        }
    }

    fn reverse_line_feed(&mut self) {
        self.cursor.full = false;
        if self.cursor.row == self.region.0 {
            self.scroll_down(self.region.0, 1);
        } else {
            self.cursor.row = self.cursor.row.saturating_sub(1);
        }
    }

    /// Retire `count` lignes en `top` et en ajoute autant en bas de la zone.
    fn scroll_up(&mut self, top: usize, count: usize) {
        let bottom = self.region.1;
        if top > bottom {
            return;
        }
        for _ in 0..count.min(bottom - top + 1) {
            let line = self.lines.remove(top);
            if top == 0 && self.main.is_none() {
                if self.history.len() >= HISTORY {
                    self.history.pop_front();
                }
                self.history.push_back(line);
            }
            self.lines.insert(bottom, vec![self.blank(); self.columns]);
        }
    }

    /// Ajoute `count` lignes vides en `top` et en retire autant en bas de la zone.
    fn scroll_down(&mut self, top: usize, count: usize) {
        let bottom = self.region.1;
        if top > bottom {
            return;
        }
        for _ in 0..count.min(bottom - top + 1) {
            self.lines.remove(bottom);
            self.lines.insert(top, vec![self.blank(); self.columns]);
        }
    }

    /// Efface les cases `from..to` d'une ligne.
    fn erase(&mut self, row: usize, from: usize, to: usize) {
        let blank = self.blank();
        let cells = self
            .lines
            .get_mut(row)
            .and_then(|line| line.get_mut(from..to));
        if let Some(cells) = cells {
            cells.fill(blank);
        }
    }

    fn erase_in_line(&mut self, mode: usize) {
        let Cursor { row, column, .. } = self.cursor;
        match mode {
            0 => self.erase(row, column, self.columns),
            1 => self.erase(row, 0, column + 1),
            2 => self.erase(row, 0, self.columns),
            _ => {}
        }
    }

    fn erase_in_display(&mut self, mode: usize) {
        let rows = match mode {
            0 => self.cursor.row + 1..self.rows,
            1 => 0..self.cursor.row,
            2 => 0..self.rows,
            3 => {
                self.history.clear();
                return;
            }
            _ => return,
        };
        for row in rows {
            self.erase(row, 0, self.columns);
        }
        self.erase_in_line(mode);
    }

    fn insert_cells(&mut self, count: usize) {
        let (blank, columns, column) = (self.blank(), self.columns, self.cursor.column);
        if let Some(line) = self.lines.get_mut(self.cursor.row) {
            for _ in 0..count.min(columns - column) {
                line.pop();
                line.insert(column, blank);
            }
        }
    }

    fn delete_cells(&mut self, count: usize) {
        let (blank, columns, column) = (self.blank(), self.columns, self.cursor.column);
        if let Some(line) = self.lines.get_mut(self.cursor.row) {
            for _ in 0..count.min(columns - column) {
                line.remove(column);
                line.push(blank);
            }
        }
    }

    fn set_private_mode(&mut self, mode: u16, on: bool) {
        match mode {
            7 => self.wrap = on,
            25 => self.cursor_visible = on,
            47 | 1047 | 1049 => self.use_second_screen(on),
            _ => {}
        }
    }

    fn use_second_screen(&mut self, on: bool) {
        if on && self.main.is_none() {
            let empty = vec![vec![BLANK; self.columns]; self.rows];
            self.main = Some((std::mem::replace(&mut self.lines, empty), self.cursor));
        } else if !on && let Some((lines, cursor)) = self.main.take() {
            (self.lines, self.cursor) = (lines, cursor);
            self.region = (0, self.rows - 1);
        }
    }

    fn reply(&mut self, text: &str) {
        if self.replies.len() + text.len() <= REPLIES {
            self.replies.extend_from_slice(text.as_bytes());
        }
    }

    /// Couleurs et vidéo inverse. Le gras est ignoré : il n'y a qu'une police.
    fn style(&mut self, params: &Params) {
        let mut codes = params.iter().flatten().copied();
        while let Some(code) = codes.next() {
            match code {
                0 => (self.ink, self.paper, self.reverse) = (TEXT, BACKGROUND, false),
                2 => self.ink = TEXT_SOFT,
                7 => self.reverse = true,
                27 => self.reverse = false,
                30..=37 => self.ink = color(code - 30),
                38 => self.ink = extended_color(&mut codes).unwrap_or(self.ink),
                39 => self.ink = TEXT,
                40..=47 => self.paper = color(code - 40),
                48 => self.paper = extended_color(&mut codes).unwrap_or(self.paper),
                49 => self.paper = BACKGROUND,
                90..=97 => self.ink = color(code - 90 + 8),
                100..=107 => self.paper = color(code - 100 + 8),
                _ => {}
            }
        }
    }
}

impl Perform for Screen {
    fn print(&mut self, character: char) {
        if self.cursor.full && self.wrap {
            self.cursor.column = 0;
            self.line_feed();
        }
        let (ink, paper) = if self.reverse {
            (self.paper, self.ink)
        } else {
            (self.ink, self.paper)
        };
        let cell = self
            .lines
            .get_mut(self.cursor.row)
            .and_then(|line| line.get_mut(self.cursor.column));
        if let Some(cell) = cell {
            *cell = Cell {
                character,
                ink,
                paper,
            };
        }
        if self.cursor.column + 1 < self.columns {
            self.cursor.column += 1;
        } else {
            self.cursor.full = true;
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x08 => self.move_to(self.cursor.row, self.cursor.column.saturating_sub(1)),
            b'\t' => self.move_to(self.cursor.row, (self.cursor.column / 8 + 1) * 8),
            b'\n' | 0x0b | 0x0c => self.line_feed(),
            b'\r' => self.move_to(self.cursor.row, 0),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        let raw = |index| {
            let value = params.iter().nth(index).and_then(|p| p.first().copied());
            usize::from(value.unwrap_or(0))
        };
        // Un nombre absent ou nul vaut 1 pour les déplacements.
        let count = raw(0).max(1);
        let Cursor { row, column, .. } = self.cursor;
        match (intermediates, action) {
            ([], 'A') => self.move_to(row.saturating_sub(count), column),
            ([], 'B' | 'e') => self.move_to(row.saturating_add(count), column),
            ([], 'C' | 'a') => self.move_to(row, column.saturating_add(count)),
            ([], 'D') => self.move_to(row, column.saturating_sub(count)),
            ([], 'E') => self.move_to(row.saturating_add(count), 0),
            ([], 'F') => self.move_to(row.saturating_sub(count), 0),
            ([], 'G' | '`') => self.move_to(row, count - 1),
            ([], 'd') => self.move_to(count - 1, column),
            ([], 'H' | 'f') => self.move_to(count - 1, raw(1).max(1) - 1),
            ([], 'J') => self.erase_in_display(raw(0)),
            ([], 'K') => self.erase_in_line(raw(0)),
            ([], 'X') => self.erase(row, column, column.saturating_add(count).min(self.columns)),
            ([], '@') => self.insert_cells(count),
            ([], 'P') => self.delete_cells(count),
            ([], 'L') if (self.region.0..=self.region.1).contains(&row) => {
                self.scroll_down(row, count);
            }
            ([], 'M') if (self.region.0..=self.region.1).contains(&row) => {
                // Des lignes supprimées par un programme ne vont pas dans l'historique.
                let history = std::mem::take(&mut self.history);
                self.scroll_up(row, count);
                self.history = history;
            }
            ([], 'S') => self.scroll_up(self.region.0, count),
            ([], 'T') => self.scroll_down(self.region.0, count),
            ([], 'm') => self.style(params),
            ([], 'r') => {
                let bottom = if raw(1) == 0 { self.rows } else { raw(1) };
                let region = (count - 1, bottom.min(self.rows) - 1);
                if region.0 < region.1 {
                    self.region = region;
                    self.move_to(0, 0);
                }
            }
            ([], 's') => self.saved_cursor = self.cursor,
            ([], 'u') => self.cursor = self.saved_cursor,
            ([], 'n') if raw(0) == 6 => {
                self.reply(&format!("\x1b[{};{}R", row + 1, column + 1));
            }
            ([], 'n') if raw(0) == 5 => self.reply("\x1b[0n"),
            ([], 'c') => self.reply("\x1b[?6c"),
            ([b'?'], 'h' | 'l') => {
                for mode in params.iter().flatten() {
                    self.set_private_mode(*mode, action == 'h');
                }
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        match (intermediates, byte) {
            ([], b'D') => self.line_feed(),
            ([], b'E') => {
                self.line_feed();
                self.cursor.column = 0;
            }
            ([], b'M') => self.reverse_line_feed(),
            ([], b'7') => self.saved_cursor = self.cursor,
            ([], b'8') => self.cursor = self.saved_cursor,
            ([], b'c') => {
                let history = std::mem::take(&mut self.history);
                let fresh = Grid::new(self.rows, self.columns).screen;
                *self = Self { history, ..fresh };
            }
            _ => {}
        }
    }
}

/// Couleurs 0 à 15. Les versions vives sont les mêmes, sauf le noir, qui devient lisible.
fn color(index: u16) -> Color {
    if index == 8 {
        return OUTLINE;
    }
    PALETTE.get(usize::from(index % 8)).copied().unwrap_or(TEXT)
}

/// Suite d'un code 38 ou 48 : « 5;n » (256 couleurs) ou « 2;r;v;b ».
fn extended_color(codes: &mut impl Iterator<Item = u16>) -> Option<Color> {
    let byte = |value: u16| u8::try_from(value).unwrap_or(u8::MAX);
    match codes.next()? {
        5 => {
            let index = codes.next()?;
            Some(match index {
                0..=15 => color(index),
                16..=231 => {
                    let level = |n: u16| byte(if n == 0 { 0 } else { 55 + 40 * n });
                    let cube = index - 16;
                    Color::Exact([level(cube / 36), level(cube / 6 % 6), level(cube % 6)])
                }
                _ => Color::Exact([byte(8 + 10 * index.saturating_sub(232).min(23)); 3]),
            })
        }
        2 => Some(Color::Exact([
            byte(codes.next()?),
            byte(codes.next()?),
            byte(codes.next()?),
        ])),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(grid: &Grid, back: usize) -> Vec<String> {
        grid.view(back)
            .map(|row| {
                let text: String = row.iter().map(|cell| cell.character).collect();
                text.trim_end().to_owned()
            })
            .collect()
    }

    fn fed(rows: usize, columns: usize, text: &str) -> Grid {
        let mut grid = Grid::new(rows, columns);
        grid.feed(text.as_bytes());
        grid
    }

    #[test]
    fn resizing_keeps_the_cursor_and_the_text_above() {
        let mut grid = fed(4, 10, "un\r\ndeux\r\ntrois\r\n/ # ls");
        grid.resize(2, 4);
        assert_eq!(lines(&grid, 0), ["troi", "/ #"]);
        assert_eq!(lines(&grid, 2), ["un", "deux"]);
        assert_eq!(grid.cursor(), Some((1, 3)));
        grid.feed(b"\r\nfin");
        grid.resize(5, 8);
        assert_eq!(lines(&grid, 0), ["/ #", "fin", "", "", ""]);
        grid.feed(b"\x1b[5;8Hx");
        assert_eq!(lines(&grid, 0).last().map(String::as_str), Some("       x"));
    }

    #[test]
    fn long_lines_wrap_and_old_ones_go_to_history() {
        let grid = fed(3, 5, "un\r\nabcdefg\r\ntrois\r\n4");
        assert_eq!(lines(&grid, 0), ["fg", "trois", "4"]);
        assert_eq!(grid.history(), 2);
        assert_eq!(lines(&grid, 1), ["abcde", "fg", "trois"]);
        assert_eq!(lines(&grid, 99), ["un", "abcde", "fg"]);
        // Une ligne pleine n'ajoute pas de ligne vide.
        assert_eq!(grid.cursor(), Some((2, 1)));
    }

    #[test]
    fn line_editing_moves_and_erases() {
        let grid = fed(2, 10, "bonjour\x1b[3D\x1b[K!\x08\x1b[2D\x1b[P\x1b[@_");
        assert_eq!(lines(&grid, 0), ["bo_j!", ""]);
    }

    #[test]
    fn full_screen_programs_leave_the_shell_intact() {
        let mut grid = fed(3, 10, "avant\r\n$ vi");
        grid.feed(b"\x1b[?1049h\x1b[H\x1b[Jtexte\x1b[3;1H\x1b[7mbas\x1b[m");
        assert_eq!(lines(&grid, 0), ["texte", "", "bas"]);
        let bottom = grid.view(0).nth(2).and_then(|row| row.first().copied());
        assert_eq!(bottom.map(|c| (c.ink, c.paper)), Some((BACKGROUND, TEXT)));
        grid.feed(b"\x1b[?1049l");
        assert_eq!(lines(&grid, 0), ["avant", "$ vi", ""]);
        assert_eq!(grid.cursor(), Some((1, 4)));
    }

    #[test]
    fn scrolling_region_keeps_the_rest() {
        let mut grid = fed(4, 5, "a\r\nb\r\nc\r\nd\x1b[2;3r\x1b[3;1H\nn");
        assert_eq!(lines(&grid, 0), ["a", "c", "n", "d"]);
        grid.feed(b"\x1b[2;1H\x1bMh");
        assert_eq!(lines(&grid, 0), ["a", "h", "c", "d"]);
        assert_eq!(grid.history(), 0);
    }

    #[test]
    fn colors_and_replies() {
        let mut grid = fed(
            1,
            9,
            "\x1b[1;34ma\x1b[38;5;196mb\x1b[38;2;1;2;3mc\x1b[0md\x1b[6n",
        );
        let inks: Vec<_> = grid.view(0).flatten().take(4).map(|c| c.ink).collect();
        assert_eq!(
            inks,
            [
                VALVE,
                Color::Exact([255, 0, 0]),
                Color::Exact([1, 2, 3]),
                TEXT
            ]
        );
        assert_eq!(grid.take_replies(), b"\x1b[1;5R");
        assert_eq!(grid.take_replies(), b"");
    }

    /// Un programme peut envoyer n'importe quoi : rien ne doit paniquer.
    #[test]
    fn random_output_never_panics() {
        let pieces = b"\x1b[?;0123456789ABCDEFGHJKLMPSTXrmsuhlnc@d`\n\r\t\x08 \xc3\xa9\xff78";
        let mut state = 0x2545_f491_u32;
        for size in [(1, 1), (2, 3), (20, 37)] {
            let mut grid = Grid::new(size.0, size.1);
            for _ in 0..200_000 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let index = usize::try_from(state >> 8).unwrap_or(0) % pieces.len();
                // Le début d'une séquence est plus fréquent, sinon elles sont rares.
                let bytes = if state.is_multiple_of(5) {
                    b"\x1b["
                } else {
                    pieces.get(index..=index).unwrap_or_default()
                };
                grid.feed(bytes);
            }
            assert_eq!(grid.view(3).count(), size.0);
            assert!(grid.view(0).all(|row| row.len() == size.1));
            let (row, column) = grid.cursor().unwrap_or_default();
            assert!(row < size.0 && column < size.1);
        }
    }
}

//! Écran d'accueil : l'heure en grand, les applis choisies, toujours à la même place, et la
//! barre qui mène à toutes les autres.

use std::time::{Duration, Instant};

use crate::{
    app::BAR,
    desk::{Entry, PLACES},
    family,
    phone::Phone,
};
use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    clock::Clock,
    icons,
    scroll::Scroll,
    text::{self, Style},
    theme::{self, MARGIN, Size},
    widgets::{Phase, Press, Touch},
};

/// Hauteur de la barre de recherche, et espace entre elle et les applis.
pub const SEARCH: f32 = 56.0;
const ABOVE: f32 = 24.0;
/// Espace entre deux rangées d'applis, et entre une icône et son nom.
const ROWS: f32 = 16.0;
const UNDER: f32 = 6.0;

/// Temps à garder le doigt sur une appli pour voir ce qu'on peut en faire.
pub const HOLD: Duration = Duration::from_millis(500);

/// Ce que l'utilisateur veut faire.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// Ouvrir l'appli de ce numéro, dont l'icône est à cette place.
    Open(usize, Rect),
    /// Voir ce qu'on peut en faire.
    Sheet(usize),
    /// Voir toutes les applis.
    All(Rect),
}

/// Mesures d'une grille d'applis.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub columns: usize,
    /// Largeur et hauteur d'une case, et côté de son icône.
    pub cell: (f32, f32),
    pub side: f32,
    pub name: Style,
    /// Espace entre deux colonnes, et entre deux rangées.
    pub gaps: (f32, f32),
}

impl Grid {
    /// Grille qui remplit la largeur de l'écran.
    pub fn new(canvas: &Canvas, columns: u8, side: f32, name: Style) -> Self {
        let count = f32::from(columns.max(1));
        let room = WIDTH - 2.0 * MARGIN;
        let wide = if columns > 3 { 0.0 } else { 12.0 };
        let width = (room - wide * (count - 1.0)) / count;
        Self {
            columns: usize::from(columns.max(1)),
            cell: (width, side + UNDER + canvas.line(name)),
            side,
            name,
            gaps: (wide, ROWS),
        }
    }

    /// Celle de l'accueil, selon la taille du texte.
    pub fn of_home(canvas: &Canvas) -> Self {
        if canvas.look().size == Size::Largest {
            Self::new(canvas, 2, 68.0, text::BODY_STRONG)
        } else {
            Self::new(canvas, 3, 60.0, text::BODY_STRONG)
        }
    }

    /// Hauteur de toutes les rangées.
    pub fn height(&self, count: usize) -> f32 {
        let rows = count.div_ceil(self.columns);
        let height: f32 = (0..rows).map(|_| self.cell.1 + self.gaps.1).sum();
        (height - self.gaps.1).max(0.0)
    }

    /// Places de `count` cases, dont la première est à `top`.
    pub fn places(&self, count: usize, top: f32) -> Vec<Rect> {
        let mut places = Vec::new();
        let (mut x, mut y) = (MARGIN, top);
        for index in 1..=count {
            places.push(Rect::new(x, y, self.cell.0, self.cell.1));
            if index % self.columns == 0 {
                (x, y) = (MARGIN, y + self.cell.1 + self.gaps.1);
            } else {
                x += self.cell.0 + self.gaps.0;
            }
        }
        places
    }

    /// Place de l'icône d'une case.
    pub fn icon(&self, cell: Rect) -> Rect {
        let x = cell.x + (cell.w - self.side) / 2.0;
        Rect::new(x, cell.y, self.side, self.side)
    }

    /// Une appli dans sa case.
    pub fn draw(&self, canvas: &mut Canvas, cell: Rect, entry: &Entry, pressed: bool) {
        let paper = if pressed {
            let around = Rect::new(cell.x, cell.y - 6.0, cell.w, cell.h + 10.0);
            canvas.rounded(around, theme::RADIUS, theme::SURFACE_HIGH);
            theme::SURFACE_HIGH
        } else {
            theme::BACKGROUND
        };
        let place = self.icon(cell);
        family::tile(canvas, place, &entry.icon, entry.family.paper());
        if entry.running {
            family::dot(canvas, place, paper);
        }
        // Un peu d'air : deux noms longs ne doivent pas se toucher.
        let room = cell.w - 6.0;
        let style = canvas.fitted(self.name, &entry.name, room);
        let under = self.side + UNDER;
        let name = Rect::new(cell.x, cell.y + under, cell.w, cell.h - under);
        canvas.centered(name, style, theme::TEXT, &entry.name);
    }
}

/// Place de la barre de recherche, en bas.
pub fn search_place(bottom: f32) -> Rect {
    let top = bottom - MARGIN - SEARCH;
    Rect::new(MARGIN, top, WIDTH - 2.0 * MARGIN, SEARCH)
}

/// Un cadre arrondi : un trait, et le fond de l'écran dedans.
pub fn frame(canvas: &mut Canvas, place: Rect, border: theme::Color, paper: theme::Color) {
    canvas.rounded(place, theme::RADIUS, border);
    canvas.rounded(place.inset(2.0), theme::RADIUS - 2.0, paper);
}

/// La barre qui mène à toutes les applis.
pub fn draw_search(canvas: &mut Canvas, place: Rect, label: &str, pressed: bool) {
    let (border, paper, ink) = if pressed {
        (theme::TEXT, theme::TEXT, theme::BACKGROUND)
    } else {
        (theme::OUTLINE, theme::BACKGROUND, theme::TEXT)
    };
    frame(canvas, place, border, paper);
    let middle = place.center().y;
    let left = place.x + MARGIN;
    icons::draw(canvas, &icons::SEARCH, at(left, middle - 12.0), 24.0, ink);
    let right = place.x + place.w - MARGIN - 24.0;
    icons::draw(canvas, &icons::GRID, at(right, middle - 12.0), 24.0, ink);
    let (x, room) = (left + 36.0, right - left - 48.0);
    let style = canvas.fitted(text::LABEL, label, room);
    canvas.text(at(x, middle - style.line / 2.0), style, ink, label);
}

/// Ce qui est affiché. L'écran est redessiné quand cela change.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    clock: Clock,
    pressed: Option<usize>,
    search: bool,
    offset: f32,
    entries: Vec<Option<Entry>>,
}

/// L'écran d'accueil.
#[derive(Default)]
pub struct Home {
    press: Press,
    scroll: Scroll,
    shown: Option<Shown>,
    /// Applis et places de leurs cases, en comptant depuis le haut de la page.
    cells: Vec<(Rect, usize, Rect)>,
    /// Fenêtre où la page se montre, et hauteur de la page.
    window: Rect,
    height: f32,
    search: Rect,
    /// Moment où l'appli tenue montre ce qu'on peut en faire.
    held: Option<Instant>,
}

impl Home {
    /// Traite un toucher.
    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        if self.press.handle(touch, &[self.search]).is_some() {
            return Some(Choice::All(self.search));
        }
        let point = self.scroll.touch(touch, self.window, self.height);
        if touch.phase == Phase::Down {
            self.held = Some(Instant::now() + HOLD);
        }
        self.held = self.held.filter(|_| self.pressed().is_some());
        let point = point?;
        let (_, app, icon) = self.cells.iter().find(|(cell, ..)| cell.contains(point))?;
        let y = icon.y - self.scroll.offset();
        Some(Choice::Open(*app, Rect { y, ..*icon }))
    }

    /// Case sous le doigt.
    fn pressed(&self) -> Option<usize> {
        let point = self.scroll.held()?;
        self.cells
            .iter()
            .position(|(cell, ..)| cell.contains(point))
    }

    /// Vrai si un doigt posé ici fait défiler les applis, quand le texte est très grand.
    pub fn scrolls(&self, start: appli::canvas::Point) -> bool {
        self.height > self.window.h + 0.5 && self.window.contains(start)
    }

    /// Moment où `tick` doit être appelé.
    pub fn deadline(&self) -> Option<Instant> {
        self.held
    }

    /// Renvoie l'appli tenue, si elle l'est depuis assez longtemps.
    pub fn tick(&mut self) -> Option<Choice> {
        self.held.take_if(|when| *when <= Instant::now())?;
        let (_, app, _) = *self.cells.get(self.pressed()?)?;
        // Lever le doigt ne doit plus ouvrir l'appli.
        self.release();
        Some(Choice::Sheet(app))
    }

    /// Oublie les doigts posés.
    pub fn release(&mut self) {
        self.press = Press::default();
        self.scroll.release();
        self.held = None;
    }

    pub fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool) {
        let mut entries: Vec<_> = phone.desk.places().map(Option::<&Entry>::cloned).collect();
        let grid = Grid::of_home(canvas);
        if grid.columns == 2 {
            // Les places ne se ressemblent plus : inutile de montrer les vides.
            entries.retain(Option::is_some);
        }
        while entries.last().is_some_and(Option::is_none) {
            entries.pop();
        }
        let height = canvas.height();
        self.search = search_place(height);
        self.height = grid.height(entries.len());
        let bottom = self.search.y - ABOVE;
        let most = grid.height(if grid.columns == 2 { 6 } else { PLACES });
        let tall = self.height.min(most);
        // De quoi laisser voir la pastille de la première rangée.
        self.window = Rect::new(0.0, bottom - tall, WIDTH, tall);

        let shown = Shown {
            clock: phone.status.clock,
            pressed: self.pressed(),
            search: self.press.current().is_some(),
            offset: self.scroll.offset(),
            entries,
        };
        if !full && self.shown.as_ref() == Some(&shown) {
            return;
        }
        canvas.fill(Rect::new(0.0, BAR, WIDTH, height - BAR), theme::BACKGROUND);
        draw_clock(canvas, &shown.clock);
        draw_search(canvas, self.search, "Chercher une appli", shown.search);

        self.cells.clear();
        let places = grid.places(shown.entries.len(), self.window.y);
        canvas.clipped(self.window.y - 10.0, bottom + 6.0, |canvas| {
            for (index, (cell, entry)) in places.iter().zip(&shown.entries).enumerate() {
                let Some(entry) = entry else {
                    self.cells.push((Rect::default(), 0, Rect::default()));
                    continue;
                };
                self.cells.push((*cell, entry.app, grid.icon(*cell)));
                let y = cell.y - shown.offset;
                let pressed = shown.pressed == Some(index);
                grid.draw(canvas, Rect { y, ..*cell }, entry, pressed);
            }
        });
        self.shown = Some(shown);
    }
}

/// L'heure en grand et la date. Renvoie le bas de la date.
pub fn draw_clock(canvas: &mut Canvas, clock: &Clock) -> f32 {
    let hour = at(MARGIN, BAR + 48.0);
    canvas.text(hour, text::HOUR, theme::TEXT, &clock.time());
    let date = at(MARGIN, BAR + 136.0);
    let day = clock.date();
    let style = canvas.fitted(text::LABEL, &day, WIDTH - 2.0 * MARGIN);
    canvas.text(date, style, theme::TEXT_SOFT, &day);
    date.y + style.line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_apps_fit_under_the_date() -> Result<(), &'static str> {
        for size in Size::ALL {
            let mut canvas = Canvas::new(720, 1560)?;
            canvas.set_look(theme::Look { day: false, size });
            let date = draw_clock(&mut canvas, &Clock::at(0));
            let grid = Grid::of_home(&canvas);
            let shown = if grid.columns == 2 { 6 } else { PLACES };
            let top = search_place(780.0).y - ABOVE - grid.height(shown);
            assert!(top >= date + 8.0, "{size:?} : {top} sous {date}");
            let places = grid.places(PLACES, top);
            let right = places.iter().map(|p| p.x + p.w).fold(0.0, f32::max);
            assert!(right <= WIDTH - MARGIN + 0.1);
        }
        Ok(())
    }
}

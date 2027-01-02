//! Toutes les applis, rangées par famille, et la recherche. C'est aussi là qu'on range l'accueil.

use std::time::Instant;

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    keyboard::{self, Keyboard},
    protocol::{Action, Header, Needs, Sign},
    scroll::Scroll,
    text,
    theme::{self, MARGIN, Size},
    widgets::{Phase, Press, Touch},
};

use crate::{
    app::{App, Place, Request, TOP},
    arrange::Arrange,
    desk::Entry,
    family::Family,
    home::{Grid, HOLD, SEARCH, draw_search, frame, search_place},
    page::{Hit, Item, Page, Row},
    phone::{Errand, Phone},
    search::search,
};

/// Nom de cet écran. Il n'est pas dans la liste : il la montre.
pub const NAME: &str = "Applis";
/// Espace entre deux familles, et sous le nom d'une famille.
const GROUPS: f32 = 18.0;
const UNDER: f32 = 10.0;
/// Espace entre les résultats et le champ, et entre le champ et le clavier.
const AROUND: f32 = 10.0;
/// Une recherche n'a pas besoin de plus de lettres.
const LONGEST: usize = 30;

/// Ce que montre l'écran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    All,
    /// Le clavier est ouvert.
    Search,
    Arrange,
}

/// L'écran.
#[derive(Default)]
pub struct Launcher {
    mode: Mode,
    /// « Ranger » a été ouvert depuis l'accueil : la flèche y ramène.
    direct: bool,
    text: String,
    keyboard: Keyboard,
    results: Page<Errand>,
    /// Ce qu'ouvre la touche Entrée.
    first: Option<Errand>,
    arrange: Arrange,
    scroll: Scroll,
    press: Press,
    /// Applis et places de leurs cases, en comptant depuis le haut de la page.
    cells: Vec<(Rect, usize, Rect)>,
    window: Rect,
    height: f32,
    field: Rect,
    held: Option<Instant>,
    requests: Vec<Request>,
    /// Applis affichées, pour suivre leur pastille.
    shown: Vec<Entry>,
    changed: bool,
}

impl Launcher {
    fn show(&mut self, mode: Mode) {
        self.mode = mode;
        self.text.clear();
        self.keyboard = Keyboard::prose();
        self.arrange = Arrange::default();
        self.release();
    }

    fn release(&mut self) {
        self.scroll.release();
        self.results.release();
        self.arrange.release();
        self.keyboard.release();
        self.press = Press::default();
        self.held = None;
        self.changed = true;
    }

    /// Case sous le doigt.
    fn pressed(&self) -> Option<usize> {
        let point = self.scroll.held()?;
        self.cells
            .iter()
            .position(|(cell, ..)| cell.contains(point))
    }

    /// Reçoit ce que le clavier écrit.
    fn write(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if bytes == b"\x7f" {
            self.text.pop();
        } else {
            let room = LONGEST.saturating_sub(self.text.chars().count());
            let text = std::str::from_utf8(bytes).unwrap_or_default();
            let typed = text.chars().filter(|c| !c.is_control());
            self.text.extend(typed.take(room));
        }
        self.scroll = Scroll::default();
        self.changed = true;
    }

    fn touch_apps(&mut self, touch: Touch) -> Option<Errand> {
        let point = self.scroll.touch(touch, self.window, self.height);
        if touch.phase == Phase::Down {
            self.held = Some(Instant::now() + HOLD);
        }
        self.held = self.held.filter(|_| self.pressed().is_some());
        let point = point?;
        let (_, app, icon) = self.cells.iter().find(|(cell, ..)| cell.contains(point))?;
        let y = icon.y - self.scroll.offset();
        Some(Errand::Open(*app, Some(Rect { y, ..*icon })))
    }

    /// Dessine les familles dans la fenêtre.
    fn draw_apps(&mut self, canvas: &mut Canvas) {
        let columns = match canvas.look().size {
            Size::Normal => 4,
            Size::Large => 3,
            Size::Largest => 2,
        };
        let name = text::BODY_STRONG;
        let name = text::Style {
            size: 14.0,
            line: 20.0,
            ..name
        };
        let grid = Grid::new(canvas, columns, 48.0, name);
        let pressed = self.pressed();
        let (window, offset) = (self.window, self.scroll.offset());
        self.cells.clear();
        canvas.fill(window, theme::BACKGROUND);
        let mut y = window.y + 4.0;
        canvas.clipped(window.y, window.y + window.h, |canvas| {
            for family in Family::ALL {
                let apps = self.shown.iter().filter(|entry| entry.family == family);
                let apps: Vec<&Entry> = apps.collect();
                if apps.is_empty() {
                    continue;
                }
                let title = at(MARGIN, y - offset);
                canvas.text(title, name, theme::TEXT_SOFT, family.name());
                y += canvas.line(name) + UNDER;
                for (cell, entry) in grid.places(apps.len(), y).into_iter().zip(&apps) {
                    let held = pressed == Some(self.cells.len());
                    self.cells.push((cell, entry.app, grid.icon(cell)));
                    let y = cell.y - offset;
                    grid.draw(canvas, Rect { y, ..cell }, entry, held);
                }
                y += grid.height(apps.len()) + GROUPS;
            }
        });
        self.height = y - window.y;
    }

    /// Ce qui est écrit, et le clavier.
    fn draw_field(&self, canvas: &mut Canvas) {
        let place = self.field;
        frame(canvas, place, theme::TEXT, theme::BACKGROUND);
        let middle = place.center().y;
        let icon = at(place.x + MARGIN, middle - 12.0);
        icons::draw(canvas, &icons::SEARCH, icon, 24.0, theme::TEXT);
        let (x, room) = (place.x + 52.0, place.w - 68.0);
        let style = canvas.fitted(text::LABEL, &self.text, room);
        let width = canvas.text(
            at(x, middle - style.line / 2.0),
            style,
            theme::TEXT,
            &self.text,
        );
        let cursor = Rect::new(x + width + 1.0, middle - 12.0, 2.0, 24.0);
        canvas.fill(cursor, theme::PATCH);
        self.keyboard
            .draw(canvas, canvas.height() - keyboard::HEIGHT);
    }

    /// Prépare les résultats de la recherche. Renvoie faux si rien n'est écrit.
    fn find(&mut self, entries: &[Entry]) -> bool {
        let Some(found) = search(entries, &self.text) else {
            self.first = None;
            return false;
        };
        let length = found.length;
        let mut items = Vec::new();
        let apps = found.apps.iter().map(|(entry, start)| {
            let row = Row::new(
                &entry.name,
                entry.family.name(),
                Errand::Open(entry.app, None),
            );
            let row = row.tile(entry.icon.clone(), entry.family.paper(), 44.0);
            Row {
                mark: Some((*start, length)),
                ..row.dot(entry.running)
            }
        });
        let apps: Vec<_> = apps.collect();
        let settings = found.settings.iter().map(|(setting, start)| Row {
            mark: Some((*start, length)),
            ..Row::new(setting.name, setting.group, setting.errand).icon(setting.icon.clone())
        });
        let settings: Vec<_> = settings.collect();
        self.first = (apps.iter().chain(&settings)).find_map(|row| row.action);
        for (title, rows) in [(NAME, apps), ("Dans les Réglages", settings)] {
            if !rows.is_empty() {
                items.push(Item::Heading(title.to_owned()));
                items.push(Item::Rows(rows));
            }
        }
        if items.is_empty() {
            let nothing = "Aucune appli ni aucun réglage ne porte ce nom.";
            items.push(Item::Text(nothing.to_owned(), theme::TEXT_SOFT));
        }
        self.results.set(items);
        true
    }
}

impl App for Launcher {
    fn name(&self) -> &'static str {
        NAME
    }

    fn icon(&self) -> Icon {
        icons::GRID
    }

    fn is_listed(&self) -> bool {
        false
    }

    fn header(&self) -> Header {
        match self.mode {
            Mode::All => Header::new(NAME),
            Mode::Search => Header {
                back: true,
                ..Header::new("Chercher")
            },
            Mode::Arrange => Header {
                back: !self.direct,
                action: Some(Action {
                    sign: Sign::Word,
                    label: "Fini".to_owned(),
                }),
                ..Header::new("Ranger")
            },
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: self.mode == Mode::Search,
            ..Needs::default()
        }
    }

    fn open(&mut self) {
        self.scroll = Scroll::default();
        self.direct = false;
        self.show(Mode::All);
    }

    fn close(&mut self) {
        self.open();
    }

    fn sleep(&mut self) {
        self.release();
    }

    fn go_to(&mut self, place: Place) {
        if place == Place::Arrange {
            self.direct = true;
            self.show(Mode::Arrange);
        }
    }

    fn back(&mut self) -> bool {
        if self.mode == Mode::All || self.direct {
            return false;
        }
        self.show(Mode::All);
        true
    }

    fn action(&mut self) {
        if !self.back() {
            self.requests.push(Request::Home);
        }
    }

    fn touch(&mut self, touch: Touch, phone: &mut Phone) {
        self.changed = true;
        let errand = match self.mode {
            Mode::Arrange => {
                self.arrange.touch(touch, &mut phone.desk);
                return;
            }
            Mode::All => {
                if self.press.handle(touch, &[self.field]).is_some() {
                    self.show(Mode::Search);
                    return;
                }
                self.touch_apps(touch)
            }
            Mode::Search => {
                let top = TOP.max(self.field.y + SEARCH + AROUND);
                let typed = self.keyboard.handle(touch, top);
                if typed == b"\r" {
                    // Ce qui vient d'être tapé n'est peut-être pas encore à l'écran.
                    self.find(phone.desk.entries());
                    phone.errand = self.first;
                    return;
                }
                self.write(&typed);
                if self.text.trim().is_empty() {
                    self.touch_apps(touch)
                } else {
                    match self.results.touch(touch) {
                        Some(Hit::Chosen(errand)) => Some(errand),
                        _ => None,
                    }
                }
            }
        };
        if errand.is_some() {
            phone.errand = errand;
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool) {
        if self.mode == Mode::Arrange {
            self.arrange.draw(canvas, phone, full);
            return;
        }
        let entries = phone.desk.entries();
        if self.shown != entries {
            self.shown = entries.to_vec();
            self.changed = true;
        }
        if !std::mem::take(&mut self.changed) && !full {
            return;
        }
        let height = canvas.height();
        let typing = self.mode == Mode::Search;
        self.field = if typing {
            let top = height - keyboard::HEIGHT - AROUND - SEARCH;
            Rect::new(MARGIN, top, WIDTH - 2.0 * MARGIN, SEARCH)
        } else {
            search_place(height)
        };
        let bottom = self.field.y - AROUND;
        canvas.fill(
            Rect::new(0.0, bottom, WIDTH, height - bottom),
            theme::BACKGROUND,
        );
        self.window = Rect::new(0.0, TOP, WIDTH, bottom - TOP);
        let entries = std::mem::take(&mut self.shown);
        let found = typing && self.find(&entries);
        self.shown = entries;
        if found {
            canvas.fill(self.window, theme::BACKGROUND);
            // Les résultats sont au plus près des doigts.
            let top = (bottom - self.results.height(canvas) + MARGIN).max(TOP);
            self.results.draw(canvas, (top, bottom), true);
        } else {
            self.draw_apps(canvas);
        }
        if typing {
            self.draw_field(canvas);
        } else {
            let pressed = self.press.current().is_some();
            draw_search(canvas, self.field, "Chercher", pressed);
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.held.into_iter().chain(self.keyboard.deadline()).min()
    }

    fn tick(&mut self) {
        let typed = self.keyboard.tick();
        self.write(&typed);
        if self.held.take_if(|when| *when <= Instant::now()).is_some()
            && let Some((_, app, _)) = self.pressed().and_then(|index| self.cells.get(index))
        {
            self.requests.push(Request::Sheet(*app));
            self.release();
        }
    }

    fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}

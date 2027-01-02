//! L'accueil du magasin : la liste, ou ce qui empêche de la lire.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons,
    protocol::STORE,
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, TOUCH, Touch},
};

use crate::{
    catalogue::{Entry, Installed, State},
    poster::{GAP, Label, Poster, ROOM, Row, TOP, draw_alert, draw_words, row_height},
};

/// Hauteur d'une affiche, et place de son icône.
const POSTER: f32 = 260.0;
const ICON: (f32, f32) = (64.0, 156.0);
/// À partir de ce nombre d'applis, seules les premières ont une affiche.
const MANY: usize = 5;
const FIRST: usize = 2;

/// La liste, ou pourquoi elle n'est pas là.
pub enum Listing {
    Reading,
    Known(Vec<Entry>),
    Offline,
    Unreadable,
}

/// Ce que l'utilisateur veut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Voir la fiche de cette appli.
    Sheet(String),
    Address,
    Retry,
    Wifi,
}

/// Ce qui est montré.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub listing: &'a Listing,
    pub installed: &'a [Installed],
    /// Appli qui se télécharge, et où elle en est.
    pub busy: Option<(&'a str, &'a str)>,
}

#[derive(Default)]
pub struct List {
    scroll: Scroll,
    window: Rect,
    height: f32,
    /// Ce qui se touche, à sa place dans la page.
    places: Vec<(Rect, Wish)>,
    shown: Option<(f32, Option<Point>)>,
}

/// Une ligne à dessiner, et ce qu'elle ouvre.
type Line<'a> = (Row<'a>, Wish);

impl List {
    pub fn release(&mut self) {
        self.scroll.release();
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Wish> {
        let point = self.scroll.touch(touch, self.window, self.height)?;
        let found = self.places.iter().find(|(place, _)| place.contains(point));
        found.map(|(_, wish)| wish.clone())
    }

    pub fn draw(&mut self, canvas: &mut Canvas, view: View<'_>, full: bool) {
        let state = Some((self.scroll.offset(), self.scroll.held()));
        if !full && self.shown == state {
            return;
        }
        self.shown = state;
        self.window = Rect::new(0.0, 0.0, WIDTH, canvas.height());
        canvas.clear(theme::BACKGROUND);
        self.places.clear();
        let apps = view.installed;
        let end = match view.listing {
            Listing::Known(entries) => self.draw_entries(canvas, entries, view),
            Listing::Reading => {
                let words = "Lecture de la liste";
                canvas.text(
                    at(MARGIN, 16.0),
                    canvas.sized(text::BODY),
                    theme::TEXT_SOFT,
                    words,
                );
                return;
            }
            Listing::Offline => {
                let y =
                    TOP + draw_alert(
                        canvas,
                        TOP - self.scroll.offset(),
                        "Pas d'internet",
                        "Connecte-toi au Wi-Fi pour voir la liste.",
                    ) + GAP;
                let [wifi, retry] = widgets::pair(y);
                self.button(canvas, wifi, "Réglages Wi-Fi", Wish::Wifi);
                self.button(canvas, retry, "Réessayer", Wish::Retry);
                self.draw_apps(canvas, y + TOUCH, "Déjà sur le téléphone", apps.iter())
            }
            Listing::Unreadable => {
                let y = TOP
                    + draw_alert(
                        canvas,
                        TOP - self.scroll.offset(),
                        "La liste est illisible",
                        "Le magasin a répondu, mais quelque chose cloche. Tes applis ne risquent rien.",
                    )
                    + GAP;
                let retry = Rect::new(MARGIN, y, ROOM, TOUCH);
                self.button(canvas, retry, "Réessayer", Wish::Retry);
                self.draw_apps(canvas, y + TOUCH, "Déjà sur le téléphone", apps.iter())
            }
        };
        self.height = end + MARGIN;
    }

    fn button(&mut self, canvas: &mut Canvas, place: Rect, label: &str, wish: Wish) {
        let (shown, held) = self.on_screen(place);
        widgets::button(canvas, shown, Kind::Secondary, None, label, held);
        self.places.push((place, wish));
    }

    /// Où se dessine cette place de la page, et si un doigt la tient.
    fn on_screen(&self, place: Rect) -> (Rect, bool) {
        let shown = Rect {
            y: place.y - self.scroll.offset(),
            ..place
        };
        let held = self
            .scroll
            .held()
            .is_some_and(|point| place.contains(point));
        (shown, held)
    }

    fn draw_entries(&mut self, canvas: &mut Canvas, entries: &[Entry], view: View<'_>) -> f32 {
        let mut entries: Vec<_> = entries
            .iter()
            .map(|entry| (State::of(entry, view.installed), entry))
            .collect();
        // Le tri garde l'ordre de la liste entre deux applis au même point.
        entries.sort_by_key(|(state, _)| *state);
        let posters = if entries.len() < MANY { MANY } else { FIRST };
        let mut y = TOP;
        for (state, entry) in entries.iter().take(posters) {
            let place = Rect::new(MARGIN, y, ROOM, POSTER);
            let (shown, held) = self.on_screen(place);
            if shown.y + shown.h > 0.0 && shown.y < self.window.h {
                let busy = view.busy.filter(|(id, _)| *id == entry.id);
                Poster {
                    paper: entry.paper,
                    icon: &entry.icon,
                    place: ICON,
                    label: Some(busy.map_or(Label::State(*state), |(_, words)| Label::Busy(words))),
                }
                .draw(canvas, shown, held);
                draw_words(canvas, shown, &entry.name, &entry.phrase);
            }
            self.places.push((place, Wish::Sheet(entry.id.clone())));
            y += POSTER + GAP;
        }
        let rest: Vec<Line<'_>> = entries
            .iter()
            .skip(posters)
            .map(|(state, entry)| {
                let detail = match state {
                    State::Update => "Mise à jour",
                    State::Missing => &entry.phrase,
                    State::Installed => "Installée",
                };
                let row = Row {
                    icon: &entry.icon,
                    name: &entry.name,
                    detail,
                };
                (row, Wish::Sheet(entry.id.clone()))
            })
            .collect();
        if !rest.is_empty() {
            y = self.draw_rows(canvas, y, rest) + GAP;
        }
        let add = Row {
            icon: &icons::LINK,
            name: "Ajouter par adresse",
            detail: "Pour une appli hors de la liste",
        };
        y = self.draw_rows(canvas, y, vec![(add, Wish::Address)]);
        // Celles que la liste ne connaît pas doivent pouvoir se retirer aussi.
        let listed = |app: &&Installed| entries.iter().any(|(_, entry)| entry.id == app.id);
        let others = view.installed.iter().filter(|app| !listed(app));
        self.draw_apps(canvas, y, "Hors de la liste", others)
    }

    /// Des applis du téléphone, sous un titre. Renvoie le bas de la page.
    fn draw_apps<'a>(
        &mut self,
        canvas: &mut Canvas,
        y: f32,
        heading: &str,
        apps: impl Iterator<Item = &'a Installed>,
    ) -> f32 {
        let details: Vec<_> = apps
            .map(|app| (app, format!("Version {}", app.version)))
            .collect();
        if details.is_empty() {
            return y;
        }
        let y = y + 2.0 * GAP;
        let style = canvas.sized(text::DETAIL);
        let place = at(MARGIN, y - self.scroll.offset());
        canvas.text(place, style, theme::TEXT_SOFT, heading);
        let rows = details.iter().map(|(app, detail)| {
            let row = Row {
                icon: &app.icon,
                name: &app.name,
                detail,
            };
            (row, Wish::Sheet(app.id.clone()))
        });
        self.draw_rows(canvas, y + style.line + 8.0, rows.collect())
    }

    fn draw_rows(&mut self, canvas: &mut Canvas, y: f32, rows: Vec<Line<'_>>) -> f32 {
        let height = row_height(canvas);
        let all: f32 = rows.iter().map(|_| height).sum();
        let (paper, _) = self.on_screen(Rect::new(MARGIN, y, ROOM, all));
        canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        let mut next = y;
        for (row, wish) in rows {
            let place = Rect::new(MARGIN, next, ROOM, height);
            let (shown, held) = self.on_screen(place);
            if next > y {
                canvas.fill(Rect { h: 1.0, ..shown }, theme::LINE);
            }
            row.draw(canvas, shown, held);
            self.places.push((place, wish));
            next += height;
        }
        next
    }
}

/// Vrai si une appli vient d'une adresse, et pas de la liste.
pub fn is_from_address(app: &Installed) -> bool {
    app.origin != STORE
}

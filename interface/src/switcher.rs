//! Le sélecteur : les applis ouvertes, de la plus récente à la plus ancienne, avec une image
//! de chacune.

use appli::{
    canvas::{Canvas, Picture, Rect, WIDTH, at},
    icons,
    scroll::Scroll,
    text,
    theme::{self, Look, MARGIN, Rgb},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

use crate::app::{App, BAR};

/// Image d'une appli, sous la barre d'état. Le bas est coupé.
const IMAGE: (f32, f32) = (158.0, 216.0);
const GAP: f32 = 12.0;
/// Haut de la partie qui défile.
const TOP: f32 = BAR + 56.0;

/// Une appli visitée, et pas encore fermée.
struct Recent {
    name: String,
    /// Son écran en petit, et les couleurs qu'il avait.
    picture: Option<(Picture, Look)>,
}

/// Les applis visitées, de la plus récente à la plus ancienne.
#[derive(Default)]
pub struct Recents {
    list: Vec<Recent>,
}

impl Recents {
    /// Cette appli vient d'être ouverte.
    pub fn visit(&mut self, name: &str) {
        let known = self.list.iter().position(|recent| recent.name == name);
        let recent = known.map_or_else(
            || Recent {
                name: name.to_owned(),
                picture: None,
            },
            |index| self.list.remove(index),
        );
        self.list.insert(0, recent);
    }

    /// Garde une image réduite de l'écran de cette appli.
    pub fn picture(&mut self, name: &str, canvas: &Canvas, screen: &[Rgb]) {
        if let Some(recent) = self.list.iter_mut().find(|recent| recent.name == name) {
            let source = Rect::new(0.0, BAR, WIDTH, WIDTH * IMAGE.1 / IMAGE.0);
            recent.picture = Some((canvas.reduced(screen, source, IMAGE), canvas.look()));
        }
    }

    /// Les applis dont l'image n'a pas ces couleurs.
    pub fn outdated(&self, look: Look) -> Vec<String> {
        let old = |recent: &&Recent| recent.picture.as_ref().is_some_and(|(_, l)| *l != look);
        let old = self.list.iter().filter(old);
        old.map(|recent| recent.name.clone()).collect()
    }

    /// Cette appli est fermée.
    pub fn forget(&mut self, name: &str) {
        self.list.retain(|recent| recent.name != name);
    }

    pub fn count(&self) -> usize {
        self.list.len()
    }
}

/// Ce que veut l'utilisateur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// Ouvrir l'appli de ce numéro, dont l'image est à cette place.
    Open(usize, Rect),
    Close(usize),
    Home,
}

/// Une appli placée sur la page.
#[derive(Clone, Copy, Debug)]
struct Card {
    app: usize,
    image: Rect,
    close: Rect,
}

impl Card {
    /// L'image et le nom, sans la croix.
    fn contains(&self, point: appli::canvas::Point) -> bool {
        let whole = Rect {
            h: IMAGE.1 + TOUCH,
            ..self.image
        };
        whole.contains(point) && !self.close.contains(point)
    }
}

/// L'écran du sélecteur.
#[derive(Default)]
pub struct Switcher {
    scroll: Scroll,
    press: Press,
    cards: Vec<Card>,
    /// Hauteur de la page et de la fenêtre, connues au premier dessin.
    height: f32,
    window: Rect,
    button: Rect,
    changed: bool,
}

impl Switcher {
    pub fn touch(&mut self, touch: Touch) -> Option<Wish> {
        self.changed = true;
        if self.press.handle(touch, &[self.button]).is_some() {
            return Some(Wish::Home);
        }
        let point = self.scroll.touch(touch, self.window, self.height)?;
        for card in &self.cards {
            if card.close.contains(point) {
                return Some(Wish::Close(card.app));
            }
            if card.contains(point) {
                let y = card.image.y - self.scroll.offset();
                return Some(Wish::Open(card.app, Rect { y, ..card.image }));
            }
        }
        // À côté des applis : on voulait sortir.
        Some(Wish::Home)
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        recents: &Recents,
        apps: &[Box<dyn App>],
        full: bool,
    ) {
        if !std::mem::take(&mut self.changed) && !full {
            return;
        }
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, BAR, WIDTH, height - BAR), theme::BACKGROUND);
        let room = WIDTH - 2.0 * MARGIN;
        let title = "Applis ouvertes";
        let style = canvas.fitted(text::TITLE, title, room);
        canvas.text(at(MARGIN, BAR + 12.0), style, theme::TEXT, title);

        self.button = Rect::new(MARGIN, height - MARGIN - TOUCH, room, TOUCH);
        self.window = Rect::new(0.0, TOP, WIDTH, self.button.y - GAP - TOP);
        self.place(recents, apps);
        if self.cards.is_empty() {
            let place = at(MARGIN, TOP + 8.0);
            let hint = "Aucune pour l'instant. Celles que tu ouvres se retrouvent ici.";
            canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, room);
        } else {
            let bottom = self.button.y - GAP;
            canvas.clipped(TOP, bottom, |canvas| self.draw_cards(canvas, recents, apps));
        }
        let pressed = self.press.current().is_some();
        let kind = Kind::Secondary;
        widgets::button(canvas, self.button, kind, None, "Accueil", pressed);
    }

    /// Range les applis par deux.
    fn place(&mut self, recents: &Recents, apps: &[Box<dyn App>]) {
        self.cards.clear();
        let mut y = TOP + 8.0;
        let right = MARGIN + IMAGE.0 + GAP;
        for recent in &recents.list {
            let Some(app) = apps.iter().position(|app| app.name() == recent.name) else {
                continue;
            };
            let even = self.cards.len().is_multiple_of(2);
            let x = if even { MARGIN } else { right };
            let image = Rect::new(x, y, IMAGE.0, IMAGE.1);
            let close = Rect::new(x + IMAGE.0 - TOUCH, y + IMAGE.1, TOUCH, TOUCH);
            self.cards.push(Card { app, image, close });
            if !even {
                y += IMAGE.1 + TOUCH + GAP;
            }
        }
        let last = self.cards.last();
        self.height = last.map_or(0.0, |card| card.close.y + TOUCH - TOP);
    }

    fn draw_cards(&self, canvas: &mut Canvas, recents: &Recents, apps: &[Box<dyn App>]) {
        let held = self.scroll.held();
        let offset = self.scroll.offset();
        for card in &self.cards {
            let Some(app) = apps.get(card.app) else {
                continue;
            };
            let image = Rect {
                y: card.image.y - offset,
                ..card.image
            };
            if image.y + image.h + TOUCH < TOP || image.y > self.window.y + self.window.h {
                continue;
            }
            let pressed = held.is_some_and(|point| card.contains(point));
            let edge = if pressed { theme::TEXT } else { theme::LINE };
            canvas.rounded(image.inset(-2.0), theme::RADIUS + 2.0, edge);
            let recent = recents.list.iter().find(|recent| recent.name == app.name());
            if let Some((picture, _)) = recent.and_then(|recent| recent.picture.as_ref()) {
                canvas.picture(at(image.x, image.y), picture, theme::RADIUS);
            } else {
                canvas.rounded(image, theme::RADIUS, theme::SURFACE);
                let center = image.center();
                let corner = at(center.x - 24.0, center.y - 24.0);
                icons::draw(canvas, &app.icon(), corner, 48.0, theme::TEXT);
            }
            if app.is_running() {
                let center = at(image.x + image.w - 12.0, image.y + 12.0);
                canvas.disc(center, 18.0, theme::BACKGROUND);
                canvas.disc(center, 12.0, theme::PATCH);
            }

            let middle = image.y + image.h + TOUCH / 2.0;
            let corner = at(image.x, middle - 10.0);
            icons::draw(canvas, &app.icon(), corner, 20.0, theme::TEXT);
            let style = canvas.fitted(text::LABEL, app.name(), image.w - 28.0 - TOUCH);
            let name = at(image.x + 28.0, middle - style.line / 2.0);
            canvas.text(name, style, theme::TEXT, app.name());
            let center = at(card.close.center().x, middle);
            let pressed = held.is_some_and(|point| card.close.contains(point));
            let ink = if pressed {
                canvas.disc(center, 20.0, theme::TEXT);
                theme::BACKGROUND
            } else {
                theme::TEXT
            };
            let corner = at(center.x - 10.0, center.y - 10.0);
            icons::draw(canvas, &icons::CLOSE, corner, 20.0, ink);
        }
    }
}

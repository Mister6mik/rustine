//! Premier démarrage : deux réglages qu'on peut faire plus tard.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons, text,
    theme::{self, MARGIN},
    widgets::{Kind, Touch},
};

use crate::{
    app::{BAR, Place},
    page::{Button, End, Hit, Item, Page, Row},
};

const SYMBOL: f32 = 64.0;

/// Ce que l'utilisateur choisit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Open(Place),
    Start,
}

/// L'écran de bienvenue.
#[derive(Debug, Default)]
pub struct Welcome {
    page: Page<Choice>,
}

impl Welcome {
    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        match self.page.touch(touch)? {
            Hit::Chosen(choice) => Some(choice),
            Hit::Slid(..) | Hit::Released(_) => None,
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let room = WIDTH - 2.0 * MARGIN;
        let mut y = BAR + 48.0;
        let (title, detail) = (
            "Bienvenue sur Rustine",
            "Deux réglages, et c'est prêt. Tu peux aussi les faire plus tard.",
        );
        if full {
            symbol(canvas, at(MARGIN, y), SYMBOL);
        }
        y += SYMBOL + 24.0;
        let style = canvas.fitted(text::TITLE, title, room);
        if full {
            canvas.text(at(MARGIN, y), style, theme::TEXT, title);
        }
        y += style.line + 8.0;
        let lines = canvas.wrap(text::BODY, detail, room);
        if full {
            canvas.paragraph(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, detail, room);
        }
        let line = canvas.line(text::BODY);
        y += lines.iter().map(|_| line).sum::<f32>() + 16.0;
        let row = |name: &str, detail: &str, place| {
            Row::new(name, detail, Choice::Open(place)).end(End::Open)
        };
        self.page.set(vec![
            Item::Rows(vec![
                row("Wi-Fi", "Choisir un réseau", Place::Wifi).icon(icons::WIFI),
                row("Affichage", "Couleurs et taille du texte", Place::Display).icon(icons::SUN),
            ]),
            Item::Buttons(vec![Button {
                label: "Commencer",
                icon: None,
                kind: Kind::Main,
                action: Choice::Start,
            }]),
        ]);
        let height = canvas.height();
        self.page.draw(canvas, (y, height), full);
    }
}

/// Le symbole de Rustine, dans un carré de ce côté.
pub fn symbol(canvas: &mut Canvas, corner: Point, side: f32) {
    // Grille de 64.
    let unit = side / 64.0;
    let place = |x: f32, y: f32| at(corner.x + unit * x, corner.y + unit * y);
    let body = place(12.0, 6.0);
    let body = Rect::new(body.x, body.y, 26.0 * unit, 52.0 * unit);
    canvas.rounded(body, 6.0 * unit, theme::TEXT);
    canvas.disc(place(39.0, 19.0), 17.0 * unit, theme::BACKGROUND);
    canvas.disc(place(39.0, 19.0), 13.0 * unit, theme::PATCH);
}

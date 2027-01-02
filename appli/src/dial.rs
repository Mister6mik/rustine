//! Le téléchargement : un cadran de soixante points qui se remplit.

use std::f32::consts::TAU;

use crate::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons::{self, Icon},
    text::{self, Style},
    theme::{self, MARGIN},
    units::amount,
    widgets::{self, Kind, Press, TOUCH, Touch},
};

/// Largeur de tout ce qui occupe l'écran.
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Rayon du cercle des points.
const RING: f32 = 148.0;
const POINTS: u8 = 60;
const PERCENT: Style = text::TITLE.exactly(2.0);

/// Ce que montre le cadran.
#[derive(Clone, Debug, PartialEq)]
pub struct View<'a> {
    /// Au centre.
    pub icon: &'a Icon,
    /// Octets reçus, et taille totale si elle est connue.
    pub progress: (u64, Option<u64>),
    /// Tout est reçu, et l'interface installe.
    pub installing: bool,
    /// Vrai si le téléchargement continue quand on quitte l'écran.
    pub lasting: bool,
}

/// Le cadran et son bouton « Annuler ».
#[derive(Debug, Default)]
pub struct Dial {
    press: Press,
    cancel: Option<Rect>,
    shown: Option<(String, String, bool)>,
}

/// De 0 à 100. `None` si la taille n'est pas connue.
#[must_use]
pub fn percent((received, total): (u64, Option<u64>)) -> Option<u8> {
    let total = total.filter(|total| *total > 0)?;
    u8::try_from((received.min(total) * 100) / total).ok()
}

impl Dial {
    /// Oublie le doigt posé.
    pub fn release(&mut self) {
        self.press = Press::default();
    }

    /// Vrai si l'utilisateur annule.
    pub fn touch(&mut self, touch: Touch) -> bool {
        let cancel: Vec<_> = self.cancel.into_iter().collect();
        self.press.handle(touch, &cancel).is_some()
    }

    /// Dessine ce qui a changé, ou tout si `full`, sous la hauteur `top`.
    pub fn draw(&mut self, canvas: &mut Canvas, top: f32, view: &View<'_>, full: bool) {
        let percent = percent(view.progress);
        let installing = view.installing || percent == Some(100);
        let (main, under) = if installing {
            (String::new(), "Installation".to_owned())
        } else {
            let main = percent.map(|percent| format!("{percent}\u{a0}%"));
            (main.unwrap_or_default(), amount(view.progress))
        };
        let held = self.press.current().is_some();
        let state = Some((main.clone(), under.clone(), held));
        if !full && self.shown == state {
            return;
        }
        self.shown = state;
        let below = Rect::new(0.0, top, WIDTH, canvas.height() - top);
        canvas.fill(below, theme::BACKGROUND);

        let center = at(WIDTH / 2.0, top + 272.0);
        let reached = if installing { Some(100) } else { percent };
        draw_points(canvas, center, reached);
        let rise = if main.is_empty() { -52.0 } else { -76.0 };
        let corner = at(center.x - 36.0, center.y + rise);
        icons::draw(canvas, view.icon, corner, 72.0, theme::TEXT);
        let band = |y: f32, h: f32| Rect::new(center.x - 110.0, center.y + y, 220.0, h);
        canvas.centered(band(-8.0, 64.0), PERCENT, theme::TEXT, &main);
        let style = canvas.fitted(text::BODY, &under, 200.0);
        let y = if main.is_empty() { 32.0 } else { 58.0 };
        canvas.centered(band(y, 28.0), style, theme::TEXT_SOFT, &under);

        if view.lasting && !installing {
            let words = "Tu peux quitter cet écran, le téléchargement continue.";
            let style = canvas.sized(text::BODY);
            let mut y = top + 460.0;
            for line in canvas.wrap(style, words, 240.0_f32.max(200.0 * style.size / 16.0)) {
                let band = Rect::new(MARGIN, y, ROOM, style.line);
                canvas.centered(band, style, theme::TEXT_SOFT, &line);
                y += style.line;
            }
        }
        self.cancel = (!installing).then(|| {
            let place = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, ROOM, TOUCH);
            widgets::button(canvas, place, Kind::Secondary, None, "Annuler", held);
            place
        });
    }
}

/// Les points du cadran, autour de ce centre. Sans pourcentage, aucun n'est allumé.
pub fn draw_points(canvas: &mut Canvas, center: Point, percent: Option<u8>) {
    let lit = percent.map(|percent| u16::from(percent) * u16::from(POINTS) / 100);
    for index in 0..POINTS {
        let big = index.is_multiple_of(5);
        let on = lit.is_some_and(|lit| u16::from(index) < lit);
        let color = if on { theme::TEXT } else { theme::OUTLINE };
        canvas.disc(place(center, index), if big { 5.0 } else { 3.0 }, color);
    }
    if let Some(lit) = lit {
        let lead = u8::try_from(lit % u16::from(POINTS)).unwrap_or(0);
        canvas.disc(place(center, lead), 12.0, theme::PATCH);
    }
}

fn place(center: Point, index: u8) -> Point {
    let angle = TAU * f32::from(index) / f32::from(POINTS);
    at(center.x + RING * angle.sin(), center.y - RING * angle.cos())
}

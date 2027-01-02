//! L'affiche d'une version de Rustine : son numéro en très grand, et une couleur à elle.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons,
    text::{self, Style},
    theme::{self, Color, MARGIN},
    widgets::{Press, TOUCH, Touch},
};

use crate::app::BAR;

/// Encre des affiches, de nuit comme de jour.
pub const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
pub const PALE: Color = Color::Exact([0xee, 0xf2, 0xf4]);
/// La pastille, à sa teinte vive.
pub const PATCH: Color = Color::Exact([0xff, 0x6b, 0x2c]);

/// Hauteur d'une affiche dans une page.
pub const HEIGHT: f32 = 200.0;
/// Largeur de ce qui occupe l'écran.
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Chiffres d'une affiche, puis ceux de l'écran entier.
const NUMBER: Style = Style {
    size: 176.0,
    line: 150.0,
    spacing: -0.035,
    ..text::TITLE.exactly(1.0)
};
const GREAT: Style = Style {
    size: 260.0,
    line: 210.0,
    ..NUMBER
};
/// Nouveautés, dans une page et sur l'écran entier.
const LINE: Style = text::BODY;
const WIDE_LINE: Style = Style {
    size: 18.0,
    line: 26.0,
    ..text::BODY
};
/// Espace entre deux nouveautés, et début de leur texte.
const BETWEEN: f32 = 8.0;
const BULLET: f32 = 18.0;

/// Chaque version change de couleur.
fn color(number: u32) -> Color {
    Color::Exact(match number % 3 {
        0 => [0x5c, 0xc8, 0xde],
        1 => [0xff, 0xd2, 0x3f],
        _ => [0xf3, 0xe8, 0xd2],
    })
}

/// Une affiche dans une page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poster {
    pub number: u32,
    /// Où en est cette version, et vrai pour la coche qui le précède.
    pub label: String,
    pub done: bool,
    /// Elle n'est pas encore installée.
    pub fresh: bool,
}

impl Poster {
    pub fn draw(&self, canvas: &mut Canvas, corner: Point) {
        let rect = Rect::new(corner.x, corner.y, ROOM, HEIGHT);
        canvas.rounded(rect, theme::RADIUS, color(self.number));
        let bottom = rect.y + rect.h;
        let number = self.number.to_string();
        let style = canvas.fitted(NUMBER, &number, ROOM - 32.0);
        let left = rect.x + rect.w - 20.0 - canvas.measure(style, &number);
        let title = text::TITLE.exactly(1.0);
        canvas.text(at(rect.x + 16.0, rect.y + 12.0), title, INK, "Rustine");
        canvas.text(at(left, bottom - style.line), style, INK, &number);
        if self.fresh {
            let center = at(rect.x + rect.w - 32.0, rect.y + 32.0);
            dot(canvas, center, 20.0, 3.0);
        }

        let mut x = rect.x + 16.0;
        let space = if self.done { 24.0 } else { 0.0 };
        let room = left - 8.0 - x - space;
        let style = canvas.fitted(text::BODY_STRONG, &self.label, room);
        let top = bottom - 12.0 - style.line;
        if self.done {
            let middle = top + style.line / 2.0;
            icons::draw(canvas, &icons::DONE, at(x, middle - 10.0), 20.0, INK);
            x += space;
        }
        canvas.text(at(x, top), style, INK, &self.label);
    }
}

/// La pastille et son contour.
fn dot(canvas: &mut Canvas, center: Point, radius: f32, ring: f32) {
    canvas.disc(center, radius, INK);
    canvas.disc(center, radius - ring, PATCH);
}

/// Dessine les nouveautés si `ink` est donnée. Renvoie leur hauteur.
pub fn news(canvas: &mut Canvas, corner: Point, news: &[String], ink: Option<Color>) -> f32 {
    list(canvas, corner, LINE, news, ink)
}

fn list(
    canvas: &mut Canvas,
    corner: Point,
    style: Style,
    news: &[String],
    ink: Option<Color>,
) -> f32 {
    let line = canvas.line(style);
    let mut y = corner.y;
    for (index, words) in news.iter().enumerate() {
        if index > 0 {
            y += BETWEEN;
        }
        let lines = canvas.wrap(style, words, ROOM - BULLET);
        if let Some(ink) = ink {
            canvas.disc(at(corner.x + 3.0, y + line / 2.0), 3.0, ink);
            for (line_index, words) in lines.iter().enumerate() {
                let down = (0..line_index).map(|_| line).sum::<f32>();
                canvas.text(at(corner.x + BULLET, y + down), style, ink, words);
            }
        }
        y += lines.iter().map(|_| line).sum::<f32>();
    }
    y - corner.y
}

/// L'écran entier d'une version qui vient d'arriver.
#[derive(Debug)]
pub struct Arrival {
    number: u32,
    news: Vec<String>,
    press: Press,
    button: Rect,
    /// Vrai si le bouton était pressé au dernier dessin.
    shown: Option<bool>,
}

impl Arrival {
    pub fn new(number: u32, news: &[String]) -> Self {
        Self {
            number,
            news: news.to_owned(),
            press: Press::default(),
            button: Rect::default(),
            shown: None,
        }
    }

    /// Papier et encre, pour la barre d'état.
    pub fn colors(&self) -> (Color, Color) {
        (color(self.number), INK)
    }

    /// Vrai si l'utilisateur continue.
    pub fn touch(&mut self, touch: Touch) -> bool {
        self.press.handle(touch, &[self.button]).is_some()
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let held = self.press.current().is_some();
        if !full && self.shown == Some(held) {
            return;
        }
        self.shown = Some(held);
        let paper = color(self.number);
        canvas.fill(Rect::new(0.0, BAR, WIDTH, canvas.height() - BAR), paper);
        let title = text::TITLE.exactly(1.0);
        canvas.text(at(MARGIN, 56.0), title, INK, "Voici Rustine");
        let number = self.number.to_string();
        let style = canvas.fitted(GREAT, &number, ROOM);
        canvas.text(at(MARGIN - 4.0, 92.0), style, INK, &number);
        dot(canvas, at(WIDTH - MARGIN - 28.0, 88.0), 28.0, 4.0);
        let mut style = WIDE_LINE;
        let place = at(MARGIN, 350.0);
        self.button = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, ROOM, TOUCH);
        // En très grand, cinq nouveautés doivent encore laisser voir le bouton.
        while list(canvas, place, style, &self.news, None) > self.button.y - 16.0 - place.y
            && style.size > 10.0
        {
            style = canvas.sized(style).exactly(0.9);
        }
        list(canvas, place, style, &self.news, Some(INK));

        let (button, ink) = if held { (PALE, INK) } else { (INK, PALE) };
        canvas.rounded(self.button, theme::RADIUS, button);
        canvas.centered(self.button, text::LABEL, ink, "Continuer");
    }
}

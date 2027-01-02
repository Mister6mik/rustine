//! Ce que les écrans du magasin ont en commun : affiches, lignes et messages.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    text,
    theme::{self, Color, MARGIN},
};

use crate::catalogue::{Paper, State};

/// Largeur de tout ce qui occupe l'écran.
pub const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Espace entre deux affiches, et au-dessus de la première.
pub const GAP: f32 = 16.0;
pub const TOP: f32 = 8.0;
/// Encre des affiches, de nuit comme de jour.
const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
const PALE: Color = Color::Exact([0xee, 0xf2, 0xf4]);
/// La pastille, à sa teinte vive.
const PATCH: Color = Color::Exact([0xff, 0x6b, 0x2c]);

/// Une affiche, et la place de son icône : haut et côté.
pub struct Poster<'a> {
    pub paper: Paper,
    pub icon: &'a Icon,
    pub place: (f32, f32),
    /// Où en est l'appli, en bas à gauche.
    pub label: Option<Label<'a>>,
}

/// Bas d'une affiche.
pub enum Label<'a> {
    State(State),
    /// Un téléchargement en cours.
    Busy(&'a str),
}

impl Poster<'_> {
    pub fn draw(&self, canvas: &mut Canvas, rect: Rect, held: bool) {
        if held {
            canvas.rounded(rect.inset(-3.0), theme::RADIUS + 3.0, theme::TEXT);
        }
        canvas.rounded(rect, theme::RADIUS, self.paper.color());
        let (top, side) = self.place;
        let corner = at(rect.x + rect.w - GAP - side, rect.y + top);
        let installed = matches!(
            self.label,
            Some(Label::State(State::Installed | State::Update))
        );
        let (dot, ring) = if installed {
            (PATCH, self.paper.needs_ring().then_some(INK))
        } else {
            (INK, None)
        };
        icons::draw_marked(canvas, self.icon, corner, side, (INK, dot, ring));
        self.draw_label(canvas, rect);
    }

    fn draw_label(&self, canvas: &mut Canvas, rect: Rect) {
        let Some(label) = &self.label else {
            return;
        };
        let (words, room) = match label {
            Label::State(State::Missing) => ("À installer", ROOM / 2.0),
            Label::State(State::Update) => ("Mise à jour", ROOM / 2.0),
            Label::State(State::Installed) => ("Installée", ROOM / 2.0),
            Label::Busy(words) => (*words, ROOM / 2.0),
        };
        let style = canvas.fitted(text::BODY_STRONG, words, room - 24.0);
        let center = rect.y + rect.h - 30.0;
        let (mut x, top) = (rect.x + GAP, center - style.line / 2.0);
        let mut ink = INK;
        match label {
            Label::State(State::Update) | Label::Busy(_) => {
                let width = canvas.measure(style, words) + 24.0;
                let pill = Rect::new(x, center - 14.0, width, 28.0);
                canvas.rounded(pill, 14.0, INK);
                (x, ink) = (x + 12.0, PALE);
            }
            Label::State(State::Installed) => {
                icons::draw(canvas, &icons::DONE, at(x, center - 10.0), 20.0, INK);
                x += 26.0;
            }
            Label::State(State::Missing) => {}
        }
        canvas.text(at(x, top), style, ink, words);
    }
}

/// Le nom et la phrase d'une affiche de la liste.
pub fn draw_words(canvas: &mut Canvas, rect: Rect, name: &str, phrase: &str) {
    let x = rect.x + GAP;
    let title = canvas.fitted(text::TITLE, name, rect.w - 2.0 * GAP);
    canvas.text(at(x, rect.y + 14.0), title, INK, name);
    let mut y = rect.y + 14.0 + title.line + 2.0;
    // La phrase tient à gauche de l'icône, même en grand.
    let (room, height) = (176.0, rect.y + rect.h - 48.0 - y);
    let mut style = canvas.sized(text::BODY);
    let mut lines = canvas.wrap(style, phrase, room);
    while lines.iter().map(|_| style.line).sum::<f32>() > height && style.size > 10.0 {
        style = style.exactly(0.9);
        lines = canvas.wrap(style, phrase, room);
    }
    for line in lines {
        canvas.text(at(x, y), style, INK, &line);
        y += style.line;
    }
}

/// Une ligne qui ouvre un écran.
pub struct Row<'a> {
    pub icon: &'a Icon,
    pub name: &'a str,
    pub detail: &'a str,
}

/// Hauteur d'une ligne.
pub fn row_height(canvas: &Canvas) -> f32 {
    (canvas.line(text::LABEL) + canvas.line(text::DETAIL) + 20.0).max(64.0)
}

impl Row<'_> {
    pub fn draw(&self, canvas: &mut Canvas, rect: Rect, held: bool) {
        let (mut ink, mut pale) = (theme::TEXT, theme::TEXT_SOFT);
        if held {
            canvas.rounded(rect, theme::RADIUS, theme::TEXT);
            (ink, pale) = (theme::BACKGROUND, theme::BACKGROUND);
        }
        let (x, room) = (rect.x + 56.0, rect.w - 56.0 - 52.0);
        let middle = rect.center().y;
        icons::draw(
            canvas,
            self.icon,
            at(rect.x + GAP, middle - 12.0),
            24.0,
            ink,
        );
        let name = canvas.fitted(text::LABEL, self.name, room);
        let detail = canvas.fitted(text::DETAIL, self.detail, room);
        let top = middle - f32::midpoint(name.line, detail.line);
        canvas.text(at(x, top), name, ink, self.name);
        canvas.text(at(x, top + name.line), detail, pale, self.detail);
        let corner = at(rect.x + rect.w - 36.0, middle - 10.0);
        icons::draw(canvas, &icons::OPEN, corner, 20.0, pale);
    }
}

/// Un message précédé du signe d'alerte. Renvoie sa hauteur.
pub fn draw_alert(canvas: &mut Canvas, y: f32, title: &str, detail: &str) -> f32 {
    let (x, room) = (52.0, WIDTH - MARGIN - 52.0);
    let mut height = canvas.paragraph(at(x, y), text::LABEL, theme::TEXT, title, room);
    let under = at(x, y + height);
    height += canvas.paragraph(under, text::DETAIL, theme::TEXT_SOFT, detail, room);
    let corner = at(MARGIN, y + height / 2.0 - 12.0);
    icons::draw(canvas, &icons::ALERT, corner, 24.0, theme::TEXT);
    height
}

/// Ce qui a mal tourné, en rouge. Renvoie sa hauteur.
pub fn draw_problem(canvas: &mut Canvas, y: f32, words: &str) -> f32 {
    let line = canvas.line(text::DETAIL);
    let corner = at(MARGIN, y + line / 2.0 - 8.0);
    icons::draw(canvas, &icons::ALERT, corner, 16.0, theme::DANGER);
    let place = at(MARGIN + 20.0, y);
    canvas.paragraph(place, text::DETAIL, theme::DANGER, words, ROOM - 20.0)
}

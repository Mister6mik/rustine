//! Les dessins communs aux écrans : la tuile d'une personne, son affiche, un champ, un avis.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    text::{self, Face, Style},
    theme::{self, Color, MARGIN},
};
use commun::contacts::Contact;

pub const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
/// Jaune, bleu, rose et blanc du design system.
pub const PAPERS: [Color; 4] = [
    Color::Exact([0xff, 0xd2, 0x3f]),
    Color::Exact([0x5c, 0xc8, 0xde]),
    Color::Exact([0xff, 0xa3, 0xb1]),
    Color::Theme([0xee, 0xf2, 0xf4], [0xc3, 0xce, 0xd4]),
];

/// La couleur d'une personne.
pub fn paper(color: u8) -> Color {
    let paper = PAPERS.get(usize::from(color)).copied();
    paper.unwrap_or(theme::TEXT)
}

fn initial(name: &str) -> String {
    let first = name.chars().find(|c| c.is_alphanumeric());
    first.map_or_else(String::new, |c| c.to_uppercase().to_string())
}

fn letter(size: f32) -> Style {
    Style {
        face: Face::ExtraBold,
        size,
        line: size,
        spacing: 0.0,
        most: 1.0,
    }
}

/// La tuile d'une personne : sa lettre sur sa couleur. Un inconnu n'a qu'une silhouette.
pub fn tile(canvas: &mut Canvas, place: Rect, contact: Option<&Contact>) {
    let name = contact.map_or_else(String::new, |contact| initial(&contact.name));
    let Some(contact) = contact.filter(|_| !name.is_empty()) else {
        canvas.rounded(place, theme::RADIUS, theme::SURFACE_HIGH);
        let corner = at(place.center().x - 12.0, place.center().y - 12.0);
        icons::draw(canvas, &icons::PERSON, corner, 24.0, theme::TEXT);
        return;
    };
    canvas.rounded(place, theme::RADIUS, paper(contact.color));
    canvas.centered(place, letter(place.h * 0.55), INK, &name);
}

/// Une tuile au coin arrondi, avec la pastille de ce qui n'est pas lu.
pub fn dot(canvas: &mut Canvas, place: Rect, behind: Color) {
    let center = at(place.x + place.w - 4.0, place.y + 4.0);
    canvas.disc(center, 8.0, behind);
    canvas.disc(center, 6.0, theme::PATCH);
}

/// L'affiche d'une personne : son nom, et sa lettre en très grand.
pub fn poster(canvas: &mut Canvas, place: Rect, name: &str, color: u8) {
    canvas.rounded(place, theme::RADIUS, paper(color));
    let size = place.h * 0.95;
    let style = letter(size);
    let first = initial(name);
    let width = canvas.measure(style, &first);
    let corner = at(
        place.x + place.w - 16.0 - width,
        place.y + place.h - size * 0.92,
    );
    canvas.text(corner, style, INK, &first);
    let title = Style {
        most: 1.0,
        ..text::TITLE
    };
    let room = (place.w - width - 48.0).max(80.0);
    let mut y = place.y + 12.0;
    for line in canvas.wrap(title, name, room).iter().take(2) {
        let line = canvas.shortened(title, line, room);
        canvas.text(at(place.x + 16.0, y), title, INK, &line);
        y += title.line;
    }
}

/// Un champ à remplir. La pastille marque l'endroit où l'on écrit.
pub fn field(canvas: &mut Canvas, place: Rect, text: &str, hint: &str, active: bool) {
    let border = if active { theme::TEXT } else { theme::OUTLINE };
    canvas.rounded(place, theme::RADIUS, border);
    canvas.rounded(place.inset(2.0), theme::RADIUS - 2.0, theme::SURFACE);
    let (left, room) = (place.x + 16.0, place.w - 48.0);
    let style = canvas.sized(text::BODY);
    let top = place.center().y - style.line / 2.0;
    let mut x = left;
    if text.is_empty() {
        let indent = if active { 14.0 } else { 0.0 };
        let hint = canvas.shortened(style, hint, room);
        canvas.text(at(left + indent, top), style, theme::TEXT_SOFT, &hint);
    } else if active {
        // D'un long texte, c'est la fin qu'on est en train d'écrire.
        let mut shown = text;
        while canvas.measure(style, shown) > room {
            let mut letters = shown.chars();
            letters.next();
            shown = letters.as_str();
        }
        x += canvas.text(at(left, top), style, theme::TEXT, shown) + 2.0;
    } else {
        let shown = canvas.shortened(style, text, room);
        canvas.text(at(left, top), style, theme::TEXT, &shown);
    }
    if active {
        caret(canvas, x + 2.0, top, style.line);
    }
}

/// Le trait où l'on écrit, coiffé de la pastille.
pub fn caret(canvas: &mut Canvas, x: f32, top: f32, line: f32) {
    canvas.fill(Rect::new(x - 1.0, top + 4.0, 2.0, line - 4.0), theme::PATCH);
    canvas.disc(at(x, top + 3.0), 4.0, theme::PATCH);
}

/// Un écran vide : ce qui manque, et pourquoi.
pub fn empty(canvas: &mut Canvas, icon: &Icon, title: &str, detail: &str) {
    let mut y = canvas.height() * 0.22;
    icons::draw(canvas, icon, at(MARGIN, y), 56.0, theme::TEXT);
    y += 72.0;
    y += canvas.paragraph(at(MARGIN, y), text::TITLE, theme::TEXT, title, ROOM) + 12.0;
    canvas.paragraph(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, detail, ROOM);
}

/// Une phrase avec le signe de l'attention. Renvoie sa hauteur.
pub fn notice(canvas: &mut Canvas, y: f32, words: &str) -> f32 {
    let line = canvas.line(text::DETAIL);
    icons::draw(
        canvas,
        &icons::ALERT,
        at(MARGIN - 4.0, y + line / 2.0 - 10.0),
        20.0,
        theme::GLUE,
    );
    canvas.paragraph(
        at(MARGIN + 20.0, y),
        text::DETAIL,
        theme::TEXT_SOFT,
        words,
        ROOM - 20.0,
    )
}

/// Le fond d'une ligne parmi plusieurs collées : seuls le premier et le dernier sont arrondis.
pub fn row(canvas: &mut Canvas, place: Rect, first: bool, last: bool, pressed: bool) -> Color {
    let paper = if pressed {
        theme::SURFACE_HIGH
    } else {
        theme::SURFACE
    };
    canvas.rounded(place, theme::RADIUS, paper);
    let half = place.h / 2.0;
    if !first {
        canvas.fill(Rect::new(place.x, place.y, place.w, half), paper);
        canvas.fill(Rect::new(place.x, place.y, place.w, 1.0), theme::LINE);
    }
    if !last {
        canvas.fill(Rect::new(place.x, place.y + half, place.w, half), paper);
    }
    paper
}

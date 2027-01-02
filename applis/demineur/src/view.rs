//! Le terrain à l'écran.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons, text,
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, TOUCH},
};

use crate::{
    State,
    field::{Cover, Field, Plot, Size},
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const GAP: f32 = 5.0;
/// Haut du terrain, sous le compte et le temps.
const TOP: f32 = 56.0;

/// Ce que font les doigts.
pub struct Hands {
    /// Case tenue.
    pub held: Option<usize>,
    /// Bouton pressé.
    pub pressed: Option<usize>,
    pub marking: bool,
}

/// « Creuser » et « Marquer ».
pub fn buttons(height: f32) -> [Rect; 2] {
    widgets::pair(height - MARGIN - TOUCH)
}

pub fn wide(height: f32) -> Rect {
    Rect::new(MARGIN, height - MARGIN - TOUCH, ROOM, TOUCH)
}

fn side(size: Size) -> f32 {
    match size {
        Size::Large => 36.0,
        Size::Small => 48.0,
    }
}

/// Place d'une case.
pub fn place(size: Size, index: usize) -> Rect {
    let wide = side(size);
    let (column, row) = (index % size.columns(), index / size.columns());
    let along = |count: usize| (0..count).fold(0.0, |sum, _| sum + wide + GAP);
    let left = f32::midpoint(WIDTH - along(size.columns()), GAP);
    Rect::new(left + along(column), TOP + along(row), wide, wide)
}

/// La case sous ce point. L'espace entre deux cases appartient à la plus proche.
pub fn plot_at(size: Size, point: Point) -> Option<usize> {
    let count = size.columns() * size.rows();
    (0..count).find(|index| place(size, *index).inset(-GAP / 2.0).contains(point))
}

/// « 01:48 ».
pub fn clock(seconds: u64) -> String {
    let seconds = seconds.min(99 * 60 + 59);
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// Le compte des pastilles, et le temps.
pub fn draw_top(canvas: &mut Canvas, field: &Field, state: State, seconds: u64) {
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, TOP - 4.0), theme::BACKGROUND);
    let time = clock(seconds);
    let style = canvas.fitted(text::TITLE, &time, 110.0);
    let wide = canvas.measure_figures(style, &time);
    let top = 26.0 - style.line / 2.0;
    canvas.figures(at(WIDTH - MARGIN - wide, top), style, theme::TEXT, &time);
    let (left, words) = if matches!(state, State::Lost(_)) {
        (MARGIN, "Touché !".to_owned())
    } else {
        canvas.disc(at(MARGIN + 10.0, 26.0), 10.0, theme::PATCH);
        let mines = field.size.mines();
        let marks = match state {
            State::Won(_) => mines,
            _ => field.marks(),
        };
        let words = format!("{marks} sur {mines}");
        (MARGIN + 28.0, words)
    };
    let style = canvas.fitted(text::TITLE, &words, WIDTH - MARGIN - wide - 12.0 - left);
    canvas.text(
        at(left, 26.0 - style.line / 2.0),
        style,
        theme::TEXT,
        &words,
    );
}

/// Dessine tout, sauf le haut. `hidden` : cette case n'a pas encore fini de s'ouvrir.
pub fn draw(
    canvas: &mut Canvas,
    field: &Field,
    state: State,
    hands: &Hands,
    hidden: impl Fn(usize) -> bool,
) {
    canvas.clear(theme::BACKGROUND);
    for (index, plot) in field.plots.iter().enumerate() {
        let place = place(field.size, index);
        let count = field.count(index);
        let waiting = hidden(index);
        match state {
            State::Lost(hit) if plot.mine && !waiting => {
                draw_mine(canvas, place, *plot, hit == index);
            }
            State::Lost(_) if plot.cover == Cover::Marked && !plot.mine => {
                draw_closed(canvas, place, false);
                draw_mark(canvas, place);
                draw_cross(canvas, place);
            }
            State::Won(_) if plot.mine => {
                draw_closed(canvas, place, false);
                draw_mark(canvas, place);
            }
            _ if plot.cover == Cover::Open && !waiting => draw_number(canvas, place, count),
            _ => {
                draw_closed(canvas, place, hands.held == Some(index));
                if plot.cover == Cover::Marked {
                    draw_mark(canvas, place);
                }
            }
        }
    }
    let size = field.size;
    let bottom = place(size, size.columns() * size.rows() - 1);
    let words = match state {
        State::Playing if !field.is_laid() => {
            "Un chiffre dit combien de mines touchent sa case. Un appui long fait l'autre geste."
        }
        State::Lost(_) => "Les mines qui manquaient se montrent.",
        _ => "",
    };
    let line = at(MARGIN, bottom.y + bottom.h + 14.0);
    canvas.paragraph(line, text::DETAIL, theme::TEXT_SOFT, words, ROOM);
    match state {
        State::Playing => {
            let names = ["Creuser", "Marquer"].into_iter().enumerate();
            for (place, (index, name)) in buttons(canvas.height()).into_iter().zip(names) {
                let chosen = hands.marking == (index == 1);
                let kind = if chosen { Kind::Main } else { Kind::Secondary };
                let pressed = hands.pressed == Some(index);
                widgets::button(canvas, place, kind, None, name, pressed);
            }
        }
        State::Lost(_) => {
            let place = wide(canvas.height());
            let icon = Some(icons::REBOOT);
            let pressed = hands.pressed.is_some();
            widgets::button(canvas, place, Kind::Main, icon, "Rejouer", pressed);
        }
        State::Won(_) => {}
    }
}

fn draw_closed(canvas: &mut Canvas, place: Rect, held: bool) {
    let paper = if held {
        theme::OUTLINE
    } else {
        theme::SURFACE_HIGH
    };
    canvas.rounded(place, 8.0, paper);
}

fn draw_mark(canvas: &mut Canvas, place: Rect) {
    canvas.disc(place.center(), place.w * 0.28, theme::PATCH);
}

/// Les chiffres se distinguent d'abord par leur forme, la couleur aide.
fn draw_number(canvas: &mut Canvas, place: Rect, count: usize) {
    let color: Color = match count {
        0 => return,
        1 => theme::VALVE,
        2 => theme::GLUE,
        3 => theme::DANGER,
        _ => theme::TEXT,
    };
    let style = text::TITLE.exactly(place.w / 50.0);
    canvas.centered(place, style, color, &count.to_string());
}

/// Une mine qui se montre : un disque et quatre pointes. Marquée, elle garde sa pastille.
fn draw_mine(canvas: &mut Canvas, place: Rect, plot: Plot, hit: bool) {
    let paper = if hit {
        theme::DANGER
    } else {
        theme::SURFACE_HIGH
    };
    canvas.rounded(place, 8.0, paper);
    if plot.cover == Cover::Marked {
        draw_mark(canvas, place);
        return;
    }
    let ink = if hit { theme::BACKGROUND } else { theme::TEXT };
    let center = place.center();
    canvas.disc(center, place.w * 0.19, ink);
    let (long, slant) = (place.w * 0.3, place.w * 0.21);
    for (x, y) in [(long, 0.0), (0.0, long), (slant, slant), (slant, -slant)] {
        let ends = [
            at(center.x - x, center.y - y),
            at(center.x + x, center.y + y),
        ];
        canvas.stroke(&ends, 2.5, ink);
    }
}

/// Une pastille posée pour rien.
fn draw_cross(canvas: &mut Canvas, place: Rect) {
    let (center, arm) = (place.center(), place.w * 0.28);
    for slant in [arm, -arm] {
        let ends = [
            at(center.x - arm, center.y - slant),
            at(center.x + arm, center.y + slant),
        ];
        canvas.stroke(&ends, 3.0, theme::TEXT);
    }
}

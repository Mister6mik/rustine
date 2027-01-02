//! Les pochettes, et le disque qui en sort.

use appli::{
    canvas::{Canvas, Point, Rect, at},
    theme::{self, Color},
};

use crate::library::Cover;

const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
const GROOVE: Color = Color::Exact([0x3a, 0x42, 0x49]);
const GLINT: Color = Color::Exact([0x87, 0x92, 0x9a]);
const ORANGE: Color = Color::Exact([0xff, 0x6b, 0x2c]);
const PAPERS: [Color; 4] = [
    Color::Exact([0xff, 0xd2, 0x3f]),
    Color::Exact([0x5c, 0xc8, 0xde]),
    Color::Exact([0xff, 0xa3, 0xb1]),
    Color::Exact([0xee, 0xf2, 0xf4]),
];
const SHAPES: u32 = 6;

/// Côté d'une pochette, et largeur avec son disque.
pub const LARGE: f32 = 240.0;
pub const SMALL: f32 = 120.0;

/// Un nombre tiré du titre, toujours le même.
fn seed(title: &str) -> u32 {
    let step = |hash: u32, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    let hash = title.bytes().fold(0x811c_9dc5, step);
    // Un dernier brassage : deux titres proches ne se ressemblent pas.
    let hash = (hash ^ hash >> 16).wrapping_mul(0x85eb_ca6b);
    hash ^ hash >> 13
}

fn paper(title: &str) -> Color {
    let index = seed(title) % 4;
    let paper = PAPERS.get(index as usize);
    paper.copied().unwrap_or(theme::SURFACE)
}

/// La pochette de ce disque, à gauche de `corner`. Sans image, une couleur et trois formes.
pub fn draw_sleeve(
    canvas: &mut Canvas,
    corner: Point,
    side: f32,
    title: &str,
    cover: Option<&Cover>,
) {
    let radius = if side > SMALL { theme::RADIUS } else { 10.0 };
    if let Some(cover) = cover {
        let picture = if side > SMALL {
            &cover.large
        } else {
            &cover.small
        };
        canvas.picture(corner, picture, radius);
        return;
    }
    canvas.rounded(
        Rect::new(corner.x, corner.y, side, side),
        radius,
        paper(title),
    );
    // Les formes sont posées sur une grille de 120.
    let unit = side / SMALL;
    let put = |x: f32, y: f32| at(corner.x + x * unit, corner.y + y * unit);
    match seed(title) / 4 % SHAPES {
        0 => {
            canvas.disc(put(36.0, 84.0), 20.0 * unit, INK);
            canvas.disc(put(78.0, 84.0), 20.0 * unit, INK);
            canvas.stroke(&[put(23.0, 29.0), put(89.0, 29.0)], 14.0 * unit, INK);
        }
        1 => {
            for y in [36.0, 60.0, 84.0] {
                canvas.stroke(&[put(22.0, y), put(98.0, y)], 9.0 * unit, INK);
            }
        }
        2 => canvas.disc(put(60.0, 60.0), 36.0 * unit, INK),
        3 => {
            let path = [
                put(28.0, 92.0),
                put(28.0, 30.0),
                put(92.0, 92.0),
                put(92.0, 30.0),
            ];
            canvas.stroke(&path, 12.0 * unit, INK);
        }
        4 => {
            for (x, top) in [(32.0, 74.0), (60.0, 52.0), (88.0, 30.0)] {
                canvas.stroke(&[put(x, top), put(x, 92.0)], 14.0 * unit, INK);
            }
        }
        _ => {
            for (place, radius) in [(32.0, 9.0), (56.0, 14.0), (86.0, 19.0)] {
                canvas.disc(put(place, 120.0 - place), radius * unit, INK);
            }
        }
    }
}

/// Le disque seul, sous la pochette.
pub fn draw_record(canvas: &mut Canvas, center: Point, radius: f32) {
    canvas.disc(center, radius + 1.0, theme::OUTLINE);
    canvas.disc(center, radius - 1.0, INK);
    if radius > SMALL / 2.0 {
        for groove in [92.0, 80.0, 68.0, 56.0] {
            canvas.disc(center, groove + 0.75, GROOVE);
            canvas.disc(center, groove - 0.75, INK);
        }
    }
}

/// L'étiquette du disque, par-dessus la pochette : orange quand il joue.
pub fn draw_label(canvas: &mut Canvas, center: Point, title: &str, covered: bool, playing: bool) {
    let halo = if covered {
        theme::BACKGROUND
    } else {
        paper(title)
    };
    canvas.disc(center, 41.0, halo);
    canvas.disc(center, 36.0, INK);
    canvas.disc(center, 32.0, if playing { ORANGE } else { theme::OUTLINE });
    canvas.disc(center, 5.0, INK);
}

/// Les reflets du disque, tournés de `angle`. Ceux que cache la pochette, qui finit à `edge`,
/// ne sont pas dessinés.
pub fn draw_glints(canvas: &mut Canvas, center: Point, angle: f32, edge: f32) {
    for (turn, radius) in [(0.0, 86.0), (2.3, 74.0), (4.2, 86.0)] {
        let place = |step: u8| {
            let angle = angle + turn + f32::from(step) * 0.07;
            at(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            )
        };
        let arc: Vec<Point> = (0..9).map(place).filter(|p| p.x > edge + 4.0).collect();
        if arc.len() > 1 {
            canvas.stroke(&arc, 3.0, GLINT);
        }
    }
}

/// Une marque sur l'étiquette : sans elle, on ne la verrait pas tourner.
pub fn draw_mark(canvas: &mut Canvas, center: Point, angle: f32) {
    let place = |radius: f32| {
        at(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        )
    };
    canvas.stroke(&[place(15.0), place(24.0)], 4.0, INK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeves_are_varied_and_stable() {
        let titles = [
            "Quai 7",
            "Marée haute",
            "Plein sud",
            "Papier",
            "En vrac",
            "Nuit",
        ];
        let looks: std::collections::BTreeSet<_> = titles
            .iter()
            .map(|title| seed(title) % (4 * SHAPES))
            .collect();
        assert!(looks.len() >= 5, "{looks:?}");
    }
}

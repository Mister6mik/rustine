//! L'affiche d'une partie gagnée : le temps, et toutes les pastilles.

use std::time::Duration;

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    text::{self, Style},
    theme::{Color, MARGIN},
};

use crate::view;

const LINEN: Color = Color::Exact([0xee, 0xf2, 0xf4]);
const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
const PATCH: Color = Color::Exact([0xff, 0x6b, 0x2c]);
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const NUMBER: Style = Style {
    spacing: -0.04,
    ..text::HOUR.exactly(112.0 / 88.0)
};
/// Entre deux pastilles.
const PACE: Duration = Duration::from_millis(50);
/// Temps que mettent toutes les pastilles à se poser.
pub const ENTRANCE: Duration = Duration::from_millis(650);

/// `record` : secondes du record d'avant. `entered` : depuis quand l'affiche est là.
pub fn draw(
    canvas: &mut Canvas,
    (seconds, record): (u64, Option<u32>),
    mines: usize,
    entered: Duration,
    pressed: bool,
) {
    let height = canvas.height();
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, height), LINEN);
    let title = canvas.sized(text::TITLE);
    let mut y = 48.0;
    canvas.text(at(MARGIN, y), title, INK, "Terrain propre");
    y += title.line;
    let time = view::clock(seconds);
    let number = canvas.fitted(NUMBER, &time, ROOM);
    canvas.text(at(MARGIN - 4.0, y), number, INK, &time);
    y += number.line + 8.0;
    let words = compared(seconds, record);
    y += canvas.paragraph(at(MARGIN, y), text::LABEL, INK, &words, ROOM) + 52.0;
    let (mut x, mut when) = (MARGIN + 28.0, Duration::ZERO);
    for index in 0..mines {
        if index > 0 && index.is_multiple_of(6) {
            (x, y) = (MARGIN + 28.0, y + 58.0);
        }
        if when <= entered {
            canvas.disc(at(x, y), 22.0, INK);
            canvas.disc(at(x, y), 18.0, PATCH);
        }
        x += 54.0;
        when += PACE;
    }
    let button = view::wide(height);
    canvas.rounded(button, 14.0, INK);
    let ink = if pressed {
        canvas.rounded(button.inset(2.0), 12.0, LINEN);
        INK
    } else {
        LINEN
    };
    canvas.centered(button, text::LABEL, ink, "Rejouer");
}

/// Le temps, face au record d'avant.
fn compared(seconds: u64, record: Option<u32>) -> String {
    let Some(record) = record.map(u64::from) else {
        return "Premier record sur ce terrain".to_owned();
    };
    match record.checked_sub(seconds) {
        Some(0) => "Aussi vite que ton record".to_owned(),
        Some(1) => "1 seconde de mieux que ton record".to_owned(),
        Some(better @ ..60) => format!("{better} secondes de mieux que ton record"),
        Some(_) => format!("Ton record était de {}", view::clock(record)),
        None => format!("Ton record est de {}", view::clock(record)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_compare_in_plain_words() {
        for (seconds, record, words) in [
            (192, None, "Premier record sur ce terrain"),
            (192, Some(210), "18 secondes de mieux que ton record"),
            (192, Some(193), "1 seconde de mieux que ton record"),
            (192, Some(192), "Aussi vite que ton record"),
            (192, Some(300), "Ton record était de 05:00"),
            (192, Some(100), "Ton record est de 01:40"),
        ] {
            assert_eq!(compared(seconds, record), words);
        }
    }
}

//! Met un chapitre en pages.

use appli::{
    canvas::{Canvas, WIDTH},
    text::{Face, Style},
};
use serde::{Deserialize, Serialize};

use crate::book::{Chapter, Kind};

/// Marge des côtés d'une page.
pub const SIDE: f32 = 24.0;
pub const ROOM: f32 = WIDTH - 2.0 * SIDE;
/// Entre deux paragraphes, pour un texte de taille normale.
const GAP: f32 = 20.0;

const SIZES: [f32; 7] = [0.76, 0.86, 1.0, 1.14, 1.29, 1.48, 1.71];
const SPACINGS: [f32; 4] = [0.85, 1.0, 1.15, 1.3];

/// Ce que règle « Aa », en plus du réglage du téléphone.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Setting {
    size: usize,
    spacing: usize,
}

impl Default for Setting {
    fn default() -> Self {
        Self {
            size: 2,
            spacing: 1,
        }
    }
}

impl Setting {
    /// Un texte plus grand, ou plus petit. `None` au bout.
    pub fn sized(self, larger: bool) -> Option<Self> {
        let size = step(self.size, larger, SIZES.len())?;
        Some(Self { size, ..self })
    }

    /// Des lignes plus écartées, ou plus serrées. `None` au bout.
    pub fn spaced(self, wider: bool) -> Option<Self> {
        let spacing = step(self.spacing, wider, SPACINGS.len())?;
        Some(Self { spacing, ..self })
    }

    fn factors(self) -> (f32, f32) {
        let size = SIZES.get(self.size).copied().unwrap_or(1.0);
        (size, SPACINGS.get(self.spacing).copied().unwrap_or(1.0))
    }

    /// Le style d'un morceau, réglage du téléphone compris.
    pub fn style(self, canvas: &Canvas, kind: Kind) -> Style {
        let (size, spacing) = self.factors();
        let (face, size) = match kind {
            Kind::Heading => (Face::ExtraBold, size * 25.0),
            Kind::Paragraph | Kind::Line => (Face::Regular, size * 21.0),
        };
        canvas.sized(Style {
            face,
            size,
            line: (size * spacing * 33.0 / 21.0).round(),
            spacing: 0.0,
            most: 1.5,
        })
    }
}

fn step(value: usize, up: bool, count: usize) -> Option<usize> {
    let value = if up {
        value.checked_add(1)
    } else {
        value.checked_sub(1)
    };
    value.filter(|value| *value < count)
}

/// Une ligne, à `y` unités du haut de la page.
#[derive(Clone, Debug)]
pub struct Line {
    pub y: f32,
    pub kind: Kind,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    /// Sa première lettre, comptée depuis le début du chapitre.
    pub start: usize,
    pub lines: Vec<Line>,
}

/// Met un chapitre en pages hautes de `height`. Il y en a toujours au moins une.
pub fn pages(canvas: &mut Canvas, chapter: &Chapter, setting: Setting, height: f32) -> Vec<Page> {
    let gap = GAP * setting.style(canvas, Kind::Paragraph).size / 21.0;
    let mut pages = vec![Page::default()];
    let (mut y, mut start) = (0.0, 0);
    for block in &chapter.blocks {
        let style = setting.style(canvas, block.kind);
        let lines = wrap(canvas, style, &block.text);
        if y > 0.0 && block.kind != Kind::Line {
            y += gap;
        }
        // Un titre n'est pas laissé seul au bas d'une page.
        let (tall, body) = (rows(lines.len()) * style.line, style.line * 2.0);
        if block.kind == Kind::Heading && y > 0.0 && y + tall + gap + body > height {
            y = height;
        }
        for (offset, text) in lines {
            if y > 0.0 && y + style.line > height {
                y = 0.0;
                pages.push(Page {
                    start: start + offset,
                    lines: Vec::new(),
                });
            }
            if let Some(page) = pages.last_mut() {
                let kind = block.kind;
                page.lines.push(Line { y, kind, text });
            }
            y += style.line;
        }
        start += block.text.chars().count() + 1;
    }
    pages
}

fn rows(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

/// Coupe un texte en lignes, chacune avec le rang de sa première lettre. Comme [`Canvas::wrap`],
/// mais chaque lettre n'est mesurée qu'une fois : un chapitre en a des milliers.
fn wrap(canvas: &mut Canvas, style: Style, text: &str) -> Vec<(usize, String)> {
    let space = canvas.measure(style, " ");
    let mut lines = vec![(0, String::new())];
    let (mut width, mut place) = (0.0, 0);
    for word in text.split(' ') {
        let wide = canvas.measure(style, word);
        let begins = place;
        place += word.chars().count() + 1;
        let Some((_, line)) = lines.last_mut() else {
            break;
        };
        if !line.is_empty() && width + space + wide <= ROOM {
            line.push(' ');
            line.push_str(word);
            width += space + wide;
            continue;
        }
        if line.is_empty() {
            lines.pop();
        }
        if wide <= ROOM {
            lines.push((begins, word.to_owned()));
            width = wide;
            continue;
        }
        // Un mot plus long qu'une ligne.
        lines.push((begins, String::new()));
        width = 0.0;
        for (rank, letter) in (begins..).zip(word.chars()) {
            let wide = canvas.measure(style, letter.encode_utf8(&mut [0; 4]));
            if width + wide > ROOM && width > 0.0 {
                lines.push((rank, String::new()));
                width = 0.0;
            }
            width += wide;
            if let Some((_, line)) = lines.last_mut() {
                line.push(letter);
            }
        }
    }
    lines
}

/// Lettres d'une page pleine, à peu près : de quoi compter les pages sans tout mettre en page.
pub fn capacity(canvas: &mut Canvas, setting: Setting, height: f32) -> usize {
    const SAMPLE: &str = "il regardait la mer, et parfois un oiseau fatigué";
    let style = setting.style(canvas, Kind::Paragraph);
    let letter = canvas.measure(style, SAMPLE) / rows(SAMPLE.chars().count());
    // Les fins de paragraphes laissent du blanc.
    let letters = ROOM / letter * (height / style.line) * 0.8;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`as` borne la valeur"
    )]
    let letters = letters as usize;
    letters.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Block;

    #[test]
    fn no_letter_is_lost_between_pages() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1384)?;
        let texts = [
            (Kind::Heading, "La lampe du phare".to_owned()),
            (
                Kind::Paragraph,
                "Une phrase assez longue pour plusieurs lignes. ".repeat(60),
            ),
            (Kind::Line, "a".repeat(300)),
        ];
        let blocks = texts.map(|(kind, text)| Block { kind, text }).to_vec();
        let chapter = Chapter {
            title: String::new(),
            blocks,
        };
        let all: Vec<char> = chapter
            .blocks
            .iter()
            .flat_map(|b| b.text.chars().chain([' ']))
            .collect();
        for setting in [
            Setting::default(),
            Setting {
                size: 6,
                spacing: 3,
            },
        ] {
            let pages = pages(&mut canvas, &chapter, setting, 500.0);
            assert!(pages.len() > 2);
            for page in &pages {
                let first = page
                    .lines
                    .first()
                    .map(|line| line.text.chars().collect::<Vec<_>>());
                let first = first.unwrap_or_default();
                assert_eq!(all.get(page.start..page.start + first.len()), Some(&*first));
                assert!(page.lines.iter().all(|line| line.y < 500.0));
            }
            let seen = pages.iter().flat_map(|page| &page.lines);
            let seen: usize = seen
                .map(|l| l.text.chars().filter(|c| *c != ' ').count())
                .sum();
            assert_eq!(seen, all.iter().filter(|c| **c != ' ').count());
        }
        Ok(())
    }
}

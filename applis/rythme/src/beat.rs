//! Les motifs, et leur fichier.

use std::{fs, io, path::Path};

use appli::file;

use crate::sound::VOICES;

/// Cases d'un motif : deux par temps.
pub const STEPS: usize = 8;
/// Motifs gardés.
pub const MOST: usize = 8;
/// Temps par minute.
pub const SPEED: (u8, u8) = (60, 180);

/// Ce qui tourne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// Temps par minute.
    pub speed: u8,
    /// Pour chaque case, un bit par son.
    pub steps: [u8; STEPS],
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            speed: 112,
            steps: [0; STEPS],
        }
    }
}

impl Pattern {
    pub fn has(&self, voice: usize, step: usize) -> bool {
        self.steps
            .get(step)
            .is_some_and(|step| step >> voice & 1 == 1)
    }

    pub fn set(&mut self, voice: usize, step: usize, on: bool) {
        if let Some(step) = self.steps.get_mut(step) {
            *step = *step & !(1 << voice) | u8::from(on) << voice;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.steps == [0; STEPS]
    }

    /// Trames entre deux cases.
    pub fn frames(&self) -> u32 {
        appli::audio::RATE * 30 / u32::from(self.speed.max(1))
    }

    /// « 112 x...x... ..x...x. x.xxx.xx ......x. » : la vitesse, puis un mot par son.
    fn to_text(self) -> String {
        let word = |voice: usize| -> String {
            let mark = |step| if self.has(voice, step) { 'x' } else { '.' };
            [' '].into_iter().chain((0..STEPS).map(mark)).collect()
        };
        let words: String = (0..VOICES).map(word).collect();
        self.speed.to_string() + &words
    }

    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        let speed = words.next()?.parse::<u8>().ok()?.clamp(SPEED.0, SPEED.1);
        let mut pattern = Self {
            speed,
            ..Self::default()
        };
        for (voice, word) in words.take(VOICES).enumerate() {
            for (step, mark) in word.chars().take(STEPS).enumerate() {
                pattern.set(voice, step, mark == 'x');
            }
        }
        Some(pattern)
    }
}

/// Au premier lancement, trois motifs donnent envie d'essayer.
const FIRST: &str = "1
112 x...x... ..x...x. x.xxx.xx ......x.
96 x..x.x.. ..x...x. xxxxxxxx ........
124 x.x.x.x. ........ .x.x.x.x ..x...x.
";

/// Tous les motifs, et le numéro de celui qui est ouvert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Book {
    pub chosen: usize,
    pub patterns: [Pattern; MOST],
}

impl Book {
    /// Une ligne abîmée donne un motif vide.
    fn parse(text: &str) -> Self {
        let mut lines = text.lines();
        let chosen = lines.next().and_then(|line| line.parse::<usize>().ok());
        let chosen = chosen.unwrap_or(1).clamp(1, MOST) - 1;
        let mut patterns = [Pattern::default(); MOST];
        for (pattern, line) in patterns.iter_mut().zip(lines) {
            *pattern = Pattern::parse(line).unwrap_or_default();
        }
        Self { chosen, patterns }
    }

    fn to_text(&self) -> String {
        let lines = self.patterns.map(Pattern::to_text).join("\n");
        format!("{}\n{lines}\n", self.chosen + 1)
    }

    pub fn read(path: &Path) -> Self {
        match fs::read(path) {
            Ok(bytes) => Self::parse(&String::from_utf8_lossy(&bytes)),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    eprintln!("{} : {e}", path.display());
                }
                Self::parse(FIRST)
            }
        }
    }

    pub fn write(&self, path: &Path) {
        if let Err(e) = file::replace(path, self.to_text().as_bytes()) {
            eprintln!("{} : {e}", path.display());
        }
    }

    pub fn current(&self) -> Pattern {
        self.patterns.get(self.chosen).copied().unwrap_or_default()
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Pattern)) {
        if let Some(pattern) = self.patterns.get_mut(self.chosen) {
            change(pattern);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_reads_back_and_survives_damage() {
        let mut book = Book::parse(FIRST);
        assert!(book.to_text().starts_with(FIRST));
        assert!(book.current().has(0, 4) && !book.current().has(1, 4));
        book.chosen = 7;
        book.change(|pattern| pattern.set(3, 7, true));
        assert_eq!(Book::parse(&book.to_text()), book);
        let damaged = Book::parse("99\nbonjour\n255 xxxxxxxxxxxx\n\n");
        assert_eq!(
            (damaged.chosen, damaged.patterns[0]),
            (7, Pattern::default())
        );
        assert_eq!(damaged.patterns[1].speed, 180);
        assert_eq!(damaged.patterns[1].steps, [1; 8]);
    }

    #[test]
    fn a_step_is_half_a_beat() {
        let pattern = Pattern {
            speed: 120,
            ..Pattern::default()
        };
        assert_eq!(pattern.frames(), 12_000);
    }
}

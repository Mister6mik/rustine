//! Réglages choisis par l'utilisateur, gardés dans `/data/reglages`.

use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use appli::theme::{Look, Size};

/// Une ligne par réglage : son nom, une espace et sa valeur.
pub const FILE: &str = "/data/reglages";

/// Quand employer les couleurs de jour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colors {
    /// Selon l'heure.
    #[default]
    Automatic,
    Night,
    Day,
}

const COLORS: [(Colors, &str); 3] = [
    (Colors::Automatic, "auto"),
    (Colors::Night, "nuit"),
    (Colors::Day, "jour"),
];
const SIZES: [(Size, &str); 3] = [
    (Size::Normal, "normal"),
    (Size::Large, "grand"),
    (Size::Largest, "tres-grand"),
];

/// Tous les réglages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub colors: Colors,
    pub size: Size,
    pub vibration: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            colors: Colors::default(),
            size: Size::default(),
            vibration: true,
        }
    }
}

impl Preferences {
    /// Aspect à donner à l'écran, selon qu'il fait jour ou non.
    pub fn look(self, is_day: bool) -> Look {
        Look {
            day: match self.colors {
                Colors::Automatic => is_day,
                Colors::Night => false,
                Colors::Day => true,
            },
            size: self.size,
        }
    }

    /// Relit le fichier. Une ligne inconnue ou abîmée est ignorée.
    pub fn parse(text: &str) -> Self {
        let mut found = Self::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once(' ')) {
            match key {
                "couleurs" => found.colors = named(&COLORS, value).unwrap_or_default(),
                "texte" => found.size = named(&SIZES, value).unwrap_or_default(),
                "vibration" => found.vibration = value != "non",
                _ => {}
            }
        }
        found
    }

    fn to_text(self) -> String {
        format!(
            "couleurs {}\ntexte {}\nvibration {}\n",
            name(&COLORS, self.colors),
            name(&SIZES, self.size),
            if self.vibration { "oui" } else { "non" },
        )
    }

    /// Remplace le fichier d'un coup : une coupure ne le laisse pas à moitié écrit.
    pub fn save(self, path: &Path) -> io::Result<()> {
        let temporary = path.with_extension("nouveau");
        let mut file = fs::File::create(&temporary)?;
        file.write_all(self.to_text().as_bytes())?;
        file.sync_all()?;
        fs::rename(temporary, path)
    }
}

fn named<T: Copy>(names: &[(T, &str)], wanted: &str) -> Option<T> {
    names
        .iter()
        .find_map(|(value, name)| (*name == wanted).then_some(*value))
}

fn name<T: Copy + PartialEq>(names: &[(T, &'static str)], wanted: T) -> &'static str {
    names
        .iter()
        .find_map(|(value, name)| (*value == wanted).then_some(*name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_survive_a_round_trip() {
        for (colors, _) in COLORS {
            for (size, _) in SIZES {
                for vibration in [true, false] {
                    let wanted = Preferences {
                        colors,
                        size,
                        vibration,
                    };
                    assert_eq!(Preferences::parse(&wanted.to_text()), wanted);
                }
            }
        }
        let damaged = "couleurs vert\ntexte\nautre 3\n\0";
        assert_eq!(Preferences::parse(damaged), Preferences::default());
    }

    #[test]
    fn automatic_colors_follow_the_hour() {
        let mut wanted = Preferences::default();
        assert!(wanted.look(true).day && !wanted.look(false).day);
        wanted.colors = Colors::Day;
        assert!(wanted.look(false).day);
        wanted.colors = Colors::Night;
        assert!(!wanted.look(true).day);
    }
}

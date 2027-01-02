//! Réglages choisis par l'utilisateur, gardés dans `/data/reglages`.

use std::{io, path::Path, time::Duration};

use appli::{
    file,
    theme::{Look, Size},
};
use son::LOUDEST;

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

/// Quand éteindre l'écran que personne ne touche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sleep {
    HalfMinute,
    #[default]
    Minute,
    FiveMinutes,
    Never,
}

impl Sleep {
    pub const ALL: [Self; 4] = [
        Self::HalfMinute,
        Self::Minute,
        Self::FiveMinutes,
        Self::Never,
    ];

    /// Délai, s'il y en a un.
    pub fn after(self) -> Option<Duration> {
        match self {
            Self::HalfMinute => Some(Duration::from_secs(30)),
            Self::Minute => Some(Duration::from_secs(60)),
            Self::FiveMinutes => Some(Duration::from_secs(300)),
            Self::Never => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::HalfMinute => "30 secondes",
            Self::Minute => "1 minute",
            Self::FiveMinutes => "5 minutes",
            Self::Never => "Jamais",
        }
    }
}

const SLEEPS: [(Sleep, &str); 4] = [
    (Sleep::HalfMinute, "30"),
    (Sleep::Minute, "60"),
    (Sleep::FiveMinutes, "300"),
    (Sleep::Never, "jamais"),
];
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
    /// Volume des sons, de 0 à [`LOUDEST`].
    pub volume: u8,
    pub sleep: Sleep,
    /// Le conseil sur le geste de retour a servi.
    pub tip_seen: bool,
    /// L'écran de bienvenue est passé.
    pub welcomed: bool,
    /// Dernière version de Rustine présentée à l'utilisateur.
    pub version: u32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            colors: Colors::default(),
            size: Size::default(),
            vibration: true,
            volume: 6,
            sleep: Sleep::default(),
            tip_seen: false,
            welcomed: false,
            version: 0,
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
                "veille" => found.sleep = named(&SLEEPS, value).unwrap_or_default(),
                "conseil" => found.tip_seen = value == "vu",
                "bienvenue" => found.welcomed = value == "vu",
                "version" => found.version = value.parse().unwrap_or_default(),
                "volume" => {
                    let volume = value.parse().ok().filter(|volume| *volume <= LOUDEST);
                    found.volume = volume.unwrap_or(found.volume);
                }
                "vibration" => found.vibration = value != "non",
                _ => {}
            }
        }
        found
    }

    fn to_text(self) -> String {
        let seen = |seen: bool| if seen { "vu" } else { "non" };
        format!(
            "couleurs {}\ntexte {}\nvibration {}\nvolume {}\nveille {}\nconseil {}\nbienvenue {}\nversion {}\n",
            name(&COLORS, self.colors),
            name(&SIZES, self.size),
            if self.vibration { "oui" } else { "non" },
            self.volume,
            name(&SLEEPS, self.sleep),
            seen(self.tip_seen),
            seen(self.welcomed),
            self.version,
        )
    }

    /// Remplace le fichier d'un coup : une coupure ne le laisse pas à moitié écrit.
    pub fn save(self, path: &Path) -> io::Result<()> {
        file::replace(path, self.to_text().as_bytes())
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
                    for sleep in Sleep::ALL {
                        let wanted = Preferences {
                            colors,
                            size,
                            vibration,
                            volume: if vibration { 0 } else { LOUDEST },
                            sleep,
                            tip_seen: vibration,
                            welcomed: !vibration,
                            version: 21,
                        };
                        assert_eq!(Preferences::parse(&wanted.to_text()), wanted);
                    }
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

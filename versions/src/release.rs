//! L'annonce d'une version publiée : son numéro, son image et ce qu'elle apporte.

use std::fmt;

use crate::{Hash, Kept, LARGEST, hex, unhex};

/// Nouveautés gardées, et longueur de chacune : elles doivent tenir à l'écran.
const MOST_NEWS: usize = 5;
const LONGEST_NEWS: usize = 90;

/// Une version publiée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Son numéro.
    pub number: u32,
    /// Taille de son image, en octets.
    pub size: u64,
    /// Empreinte de son image.
    pub hash: Hash,
    /// Ce qu'elle apporte, une phrase courte par nouveauté.
    pub news: Vec<String>,
}

impl Release {
    /// Lit une annonce : une ligne par valeur, son nom, une espace et elle-même. `None` si
    /// elle est incomplète ou invraisemblable. Une ligne inconnue est ignorée.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let value = |wanted: &str| {
            let mut lines = text.lines().filter_map(|line| line.split_once(' '));
            lines.find_map(|(key, value)| (key == wanted).then_some(value.trim()))
        };
        let size = value("taille")?.parse().ok()?;
        if size == 0 || size > LARGEST {
            return None;
        }
        Some(Self {
            number: value("version")?
                .parse()
                .ok()
                .filter(|number| *number > 0)?,
            size,
            hash: unhex(value("sha256")?)?,
            news: news(
                text.lines()
                    .filter_map(|line| line.strip_prefix("nouveau ")),
            ),
        })
    }

    /// Cette version, une fois son image rangée.
    #[must_use]
    pub fn kept(&self) -> Kept {
        Kept {
            number: self.number,
            hash: self.hash,
        }
    }
}

/// Nouveautés prêtes à être montrées, une par ligne.
pub fn news<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    lines
        .map(|line| {
            let shown = line.trim().chars().filter(|c| !c.is_control());
            shown.take(LONGEST_NEWS).collect::<String>()
        })
        .filter(|line| !line.is_empty())
        .take(MOST_NEWS)
        .collect()
}

impl fmt::Display for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "version {}", self.number)?;
        writeln!(f, "taille {}", self.size)?;
        writeln!(f, "sha256 {}", hex(&self.hash))?;
        for line in &self.news {
            writeln!(f, "nouveau {line}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Release;
    use crate::{LARGEST, hash};

    fn release() -> Release {
        Release {
            number: 22,
            size: 4_800_000,
            hash: hash(b"image"),
            news: vec!["L'écran s'allume plus vite.".to_owned(), "Deux.".to_owned()],
        }
    }

    #[test]
    fn an_announcement_survives_a_round_trip() {
        let text = release().to_string();
        assert_eq!(Release::parse(&text), Some(release()));
        assert_eq!(
            Release::parse(&format!("futur 3\n{text}\nrien")),
            Some(release())
        );
    }

    #[test]
    fn a_doubtful_announcement_is_ignored() {
        let text = release().to_string();
        for line in ["version", "taille", "sha256"] {
            let missing: Vec<_> = text.lines().filter(|l| !l.starts_with(line)).collect();
            assert_eq!(Release::parse(&missing.join("\n")), None, "{line}");
        }
        let heavy = text.replace("4800000", &(LARGEST + 1).to_string());
        assert_eq!(Release::parse(&heavy), None);
        assert_eq!(
            Release::parse(&text.replace("version 22", "version 0")),
            None
        );
        assert_eq!(Release::parse("<html>404</html>"), None);
    }

    #[test]
    fn news_stay_short_enough_for_the_screen() {
        let long = "é".repeat(500);
        let text = format!(
            "{}nouveau {long}\nnouveau \nnouveau a\x07b\n{}",
            release(),
            "nouveau c\n".repeat(9)
        );
        let news = Release::parse(&text).map_or_default(|release| release.news);
        assert_eq!(news.len(), 5);
        assert_eq!(news.get(2).map(|line| line.chars().count()), Some(90));
        assert_eq!(news.get(3).map(String::as_str), Some("ab"));
    }
}

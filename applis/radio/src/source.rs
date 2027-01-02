//! D'où viennent les postes : l'annuaire libre radio-browser.info, sans compte ni clé.
//!
//! Seuls partent les mots tapés dans la recherche. Le poste choisi, lui, sait qu'on l'écoute.

use std::{
    sync::mpsc::{self, Receiver},
    thread,
};

use reseau::{Live, Trouble};
use serde::Deserialize;

use crate::stations::Station;

/// Lettres gardées d'un nom.
const LONGEST: usize = 48;

/// Les deux demandes faites à internet. Les essais y répondent eux-mêmes.
#[derive(Clone, Copy)]
pub struct Source {
    /// Les postes dont le nom contient ces mots, ou les plus aimés de France.
    pub find: fn(&str) -> Result<Vec<Station>, Trouble>,
    pub listen: fn(&str) -> Result<Live, Trouble>,
}

/// Un poste de l'annuaire, rempli par des inconnus.
#[derive(Deserialize)]
struct Entry {
    name: String,
    url_resolved: String,
    #[serde(default)]
    codec: String,
    #[serde(default)]
    tags: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    countrycode: String,
}

impl Entry {
    fn station(self) -> Option<Station> {
        let name = tidy(&self.name);
        let usable = self.codec == "MP3" && self.url_resolved.starts_with("https://");
        if !usable || name.is_empty() {
            return None;
        }
        let genre = self.tags.split(',').map(tidy).find(|tag| !tag.is_empty());
        let genre = genre.map(|genre| capital(&genre));
        let country = Some(tidy(&self.country))
            .filter(|country| self.countrycode != "FR" && !country.is_empty());
        let about: Vec<_> = genre.into_iter().chain(country).collect();
        Some(Station {
            name,
            address: self.url_resolved,
            about: about.join(", "),
        })
    }
}

/// Une ligne courte, sans blancs inutiles.
fn tidy(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let line = words.join(" ");
    let line: String = line.chars().filter(|c| !c.is_control()).collect();
    line.chars().take(LONGEST).collect()
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}

/// Lit une réponse de l'annuaire. Le même poste y est souvent plusieurs fois.
pub fn read(body: &[u8]) -> Result<Vec<Station>, Trouble> {
    let entries: Vec<Entry> =
        serde_json::from_slice(body).map_err(|e| Trouble::Unreachable(format!("réponse : {e}")))?;
    let mut stations: Vec<Station> = Vec::new();
    for station in entries.into_iter().filter_map(Entry::station) {
        let same = |other: &Station| other.address == station.address || other.name == station.name;
        if !stations.iter().any(same) {
            stations.push(station);
        }
    }
    Ok(stations)
}

#[cfg(not(feature = "essai"))]
pub const INTERNET: Source = Source {
    find: |words| {
        /// L'annuaire est tenu par des bénévoles, sur plusieurs machines.
        const SERVERS: [&str; 3] = ["de1", "fi1", "all"];
        /// Une réponse plus longue n'en est pas une.
        const LIMIT: u64 = 500_000;
        let words = words.trim();
        let wanted = if words.is_empty() {
            "countrycode=FR".to_owned()
        } else {
            format!("name={}", reseau::encoded(words))
        };
        let mut trouble = Trouble::Stopped;
        for server in SERVERS {
            let address = format!(
                "https://{server}.api.radio-browser.info/json/stations/search?{wanted}\
                 &codec=MP3&is_https=true&hidebroken=true&order=votes&reverse=true&limit=40"
            );
            match reseau::get(&address, LIMIT).and_then(|body| read(&body)) {
                Ok(stations) => return Ok(stations),
                Err(e) => trouble = e,
            }
        }
        Err(trouble)
    },
    listen: reseau::listen,
};

/// Dans QEMU, internet est absent : deux fichiers le remplacent.
#[cfg(feature = "essai")]
pub const INTERNET: Source = Source {
    find: |_| {
        let body = std::fs::read("/data/essai/postes.json");
        read(&body.map_err(|e| Trouble::Unreachable(e.to_string()))?)
    },
    listen: |_| {
        let file = std::fs::File::open("/data/essai/poste.mp3");
        Ok(Live {
            sound: Box::new(file.map_err(|e| Trouble::Unreachable(e.to_string()))?),
            every: std::num::NonZeroUsize::new(8000),
        })
    },
};

/// Travaille dans un autre fil : l'écran ne doit pas attendre le réseau.
pub fn ask<T: Send + 'static>(
    question: impl FnOnce() -> Result<T, Trouble> + Send + 'static,
) -> Receiver<Result<T, Trouble>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        // Personne n'attend plus la réponse si l'écran a changé.
        let _ = sender.send(question());
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_directory_is_cleaned_up() -> Result<(), Trouble> {
        let body = br#"[
            {"name":"  Jazz\tdu port ","url_resolved":"https://a.example/1","codec":"MP3","tags":"jazz,soul","country":"France","countrycode":"FR"},
            {"name":"Jazz du port","url_resolved":"https://a.example/2","codec":"MP3"},
            {"name":"Onda blu","url_resolved":"https://a.example/3","codec":"MP3","tags":"","country":"Italy","countrycode":"IT"},
            {"name":"Autre son","url_resolved":"https://a.example/4","codec":"AAC+"},
            {"name":"En clair","url_resolved":"http://a.example/5","codec":"MP3"},
            {"name":" ","url_resolved":"https://a.example/6","codec":"MP3"}
        ]"#;
        let found = read(body)?;
        let names: Vec<_> = found
            .iter()
            .map(|s| (s.name.as_str(), s.about.as_str()))
            .collect();
        assert_eq!(names, [("Jazz du port", "Jazz"), ("Onda blu", "Italy")]);
        assert!(read(b"<html>").is_err());
        Ok(())
    }
}

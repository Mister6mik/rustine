//! Ce que l'utilisateur a rangé sur l'accueil, gardé dans `/data/accueil`.
//!
//! Chaque appli a une clé : l'identifiant de son paquet, ou son nom précédé d'un point pour un
//! écran de Rustine. Une place garde sa clé même si l'appli manque : elle la retrouve en
//! revenant, si personne ne l'a prise.

use std::path::{Path, PathBuf};

use appli::{file, icons::Icon};

use crate::{app::App, family::Family, log::log};

/// Une ligne par chose à retenir.
pub const FILE: &str = "/data/accueil";
/// Nombre de places de l'accueil.
pub const PLACES: usize = 12;

/// L'accueil d'un téléphone neuf. Les applis absentes ne laissent pas de trou.
const FIRST: [&str; 9] = [
    "musique",
    "radio",
    "lecture",
    "meteo",
    "listes",
    "bloc-notes",
    "horloge",
    "reveil",
    ".Réglages",
];

/// Une appli, telle que l'accueil et la liste complète la montrent.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub name: String,
    pub icon: Icon,
    pub family: Family,
    /// Ouverte en ce moment.
    pub running: bool,
    /// Son numéro dans l'interface.
    pub app: usize,
}

/// Toutes les applis, et celles de l'accueil.
#[derive(Debug, Default)]
pub struct Desk {
    entries: Vec<Entry>,
    places: [Option<String>; PLACES],
    /// Applis déjà vues : les autres viennent d'être installées.
    known: Vec<String>,
    /// Les places ont été remplies une première fois.
    settled: bool,
    path: Option<PathBuf>,
}

/// Les applis que l'utilisateur peut ouvrir, dans l'ordre de l'interface.
pub fn entries(apps: &[Box<dyn App>]) -> Vec<Entry> {
    let listed = apps.iter().enumerate().filter(|(_, app)| app.is_listed());
    listed
        .map(|(index, app)| {
            let (key, family) = app.package().map_or_else(
                || {
                    let family = match app.name() {
                        "Dessin" => Family::Play,
                        _ => Family::Phone,
                    };
                    (format!(".{}", app.name()), family)
                },
                |package| {
                    let family = Family::of(&package.id, &package.family);
                    (package.id.clone(), family)
                },
            );
            Entry {
                key,
                name: app.name().to_owned(),
                icon: app.icon(),
                family,
                running: app.is_running(),
                app: index,
            }
        })
        .collect()
}

impl Desk {
    /// `/data` est ouverte : ce qui y est gardé remplace ce qu'on avait supposé.
    pub fn open(&mut self, path: &Path) {
        self.path = Some(path.to_owned());
        self.settled = false;
        self.places = Default::default();
        self.known = Vec::new();
        if let Ok(text) = std::fs::read_to_string(path) {
            self.parse(&text);
        }
    }

    /// Relit le fichier. Une ligne abîmée est ignorée.
    fn parse(&mut self, text: &str) {
        for line in text.lines() {
            let Some((word, key)) = line.split_once(' ') else {
                continue;
            };
            if word == "vue" {
                self.known.push(key.to_owned());
            } else if let Some(place) = word
                .parse()
                .ok()
                .and_then(|n: usize| self.places.get_mut(n))
            {
                *place = Some(key.to_owned());
            }
        }
        self.settled = !self.known.is_empty();
    }

    fn to_text(&self) -> String {
        let places = self.places.iter().enumerate();
        let places = places.filter_map(|(n, key)| Some(format!("{n} {}\n", key.as_ref()?)));
        let known = self.known.iter().map(|key| format!("vue {key}\n"));
        places.chain(known).collect()
    }

    fn save(&self) {
        if let Some(path) = &self.path
            && let Err(e) = file::replace(path, self.to_text().as_bytes())
        {
            log(&format!("accueil : {e}"));
        }
    }

    /// Suit les applis présentes. `ready` est vrai quand leur liste est complète : celles qu'on
    /// n'a jamais vues prennent alors une place.
    pub fn follow(&mut self, entries: Vec<Entry>, ready: bool) {
        self.entries = entries;
        if !ready {
            return;
        }
        let new = |known: &[String], entry: &&Entry| !known.contains(&entry.key);
        let new: Vec<String> = (self.entries.iter())
            .filter(|entry| new(&self.known, entry))
            .map(|entry| entry.key.clone())
            .collect();
        if new.is_empty() {
            return;
        }
        if self.settled {
            for key in &new {
                self.add(key);
            }
        } else {
            self.settled = true;
            let present = FIRST.iter().filter(|key| new.iter().any(|new| new == *key));
            for (place, key) in self.places.iter_mut().zip(present) {
                *place = Some((*key).to_owned());
            }
        }
        self.known.extend(new);
        self.save();
    }

    /// Toutes les applis.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn find(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// L'appli de ce numéro.
    pub fn of(&self, app: usize) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.app == app)
    }

    /// L'appli de chaque place.
    pub fn places(&self) -> impl Iterator<Item = Option<&Entry>> {
        self.places.iter().map(|key| self.find(key.as_ref()?))
    }

    pub fn is_placed(&self, key: &str) -> bool {
        self.places.iter().flatten().any(|placed| placed == key)
    }

    /// Une place que rien n'occupe à l'écran.
    fn free(&self) -> Option<usize> {
        self.places().position(|entry| entry.is_none())
    }

    pub fn is_full(&self) -> bool {
        self.free().is_none()
    }

    fn add(&mut self, key: &str) {
        if self.is_placed(key) {
            return;
        }
        if let Some(place) = self.free().and_then(|n| self.places.get_mut(n)) {
            *place = Some(key.to_owned());
        }
    }

    /// Met une appli à la première place libre.
    pub fn pin(&mut self, key: &str) {
        self.add(key);
        self.save();
    }

    /// Retire une appli de l'accueil. Elle reste dans la liste complète.
    pub fn unpin(&mut self, key: &str) {
        for place in &mut self.places {
            place.take_if(|placed| placed == key);
        }
        self.save();
    }

    /// Échange deux places.
    pub fn swap(&mut self, a: usize, b: usize) {
        if a < PLACES && b < PLACES && a != b {
            self.places.swap(a, b);
            self.save();
        }
    }

    /// Cette appli est retirée du téléphone : si elle revient, ce sera une nouvelle.
    pub fn forget(&mut self, key: &str) {
        self.known.retain(|known| known != key);
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use appli::icons;

    use super::*;

    fn some(keys: &[&str]) -> Vec<Entry> {
        let entry = |(app, key): (usize, &&str)| Entry {
            key: (*key).to_owned(),
            name: (*key).to_owned(),
            icon: icons::MUSIC,
            family: Family::Daily,
            running: false,
            app,
        };
        keys.iter().enumerate().map(entry).collect()
    }

    fn keys(desk: &Desk) -> Vec<&str> {
        let places = desk.places();
        let mut keys: Vec<_> = places.map(|e| e.map_or("-", |e| e.key.as_str())).collect();
        while keys.last() == Some(&"-") {
            keys.pop();
        }
        keys
    }

    #[test]
    fn places_are_kept_and_new_apps_take_the_first_free_one() {
        let mut desk = Desk::default();
        desk.follow(some(&["radio"]), false);
        assert_eq!(
            keys(&desk),
            Vec::<&str>::new(),
            "la liste n'est pas complète"
        );
        let first = ["snake", "horloge", "radio", ".Réglages"];
        desk.follow(some(&first), true);
        assert_eq!(keys(&desk), ["radio", "horloge", ".Réglages"]);

        desk.unpin("radio");
        desk.swap(1, 4);
        assert_eq!(keys(&desk), ["-", "-", ".Réglages", "-", "horloge"]);
        // Retirée par l'utilisateur, elle ne revient pas toute seule.
        desk.follow(some(&first), true);
        assert_eq!(keys(&desk).first(), Some(&"-"));
        desk.follow(
            some(&["snake", "horloge", "radio", ".Réglages", "jeu"]),
            true,
        );
        assert_eq!(keys(&desk), ["jeu", "-", ".Réglages", "-", "horloge"]);

        // Relu après un redémarrage, même si une appli manque un moment.
        let mut again = Desk::default();
        again.parse(&desk.to_text());
        again.follow(some(&["snake", ".Réglages"]), true);
        assert_eq!(keys(&again), ["-", "-", ".Réglages"]);
        again.follow(some(&first), true);
        assert_eq!(keys(&again), ["-", "-", ".Réglages", "-", "horloge"]);
    }

    #[test]
    fn a_full_desk_keeps_its_apps() {
        let names: Vec<String> = (0..13).map(|n| format!("a{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut desk = Desk::default();
        desk.parse("vue rien\n77 a1\nabc\n");
        desk.follow(some(&names), true);
        assert!(desk.is_full() && !desk.is_placed("a12"));
        desk.pin("a12");
        assert!(!desk.is_placed("a12"));
        // Une appli retirée du téléphone rend sa place.
        desk.forget("a3");
        let left: Vec<&str> = names.iter().filter(|n| **n != "a3").copied().collect();
        desk.follow(some(&left), true);
        desk.pin("a12");
        assert_eq!(keys(&desk).get(3), Some(&"a12"));
    }
}

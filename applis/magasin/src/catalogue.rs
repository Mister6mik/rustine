//! Ce que le magasin propose, et ce que le téléphone a déjà.

use std::{fs, path::Path};

use appli::{
    icons::Icon,
    protocol::STORE,
    theme::{Color, Rgb},
};
use paquet::{ICON, MANIFEST, Manifest, is_valid_id};
use serde::Deserialize;

/// Version de la liste que ce magasin sait lire.
const FORMAT: u32 = 1;
/// Une appli plus grosse n'est pas proposée.
const LARGEST: u64 = paquet::LARGEST;

/// Teintes des affiches, les mêmes de nuit et de jour.
const YELLOW: Rgb = [0xff, 0xd2, 0x3f];
const BLUE: Rgb = [0x5c, 0xc8, 0xde];
const PINK: Rgb = [0xff, 0xa3, 0xb1];
const PALE: Rgb = [0xee, 0xf2, 0xf4];
/// Réservée aux applis ajoutées par adresse.
const GREY: Rgb = [0xb9, 0xc4, 0xca];

/// Fond d'une affiche.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paper(Rgb);

impl Paper {
    pub const PALE: Self = Self(PALE);
    pub const GREY: Self = Self(GREY);

    pub fn color(self) -> Color {
        Color::Exact(self.0)
    }

    /// Vrai si une pastille orange s'y voit mal sans contour.
    pub fn needs_ring(self) -> bool {
        [YELLOW, PINK, GREY].contains(&self.0)
    }
}

/// Une appli de la liste.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Une phrase courte, pour l'affiche.
    pub phrase: String,
    pub description: String,
    /// Ce que cette version apporte. Peut être vide.
    pub news: String,
    pub paper: Paper,
    pub size: u64,
    /// Empreinte SHA-256 du paquet, en hexadécimal.
    pub hash: String,
    pub internet: bool,
    pub icon: Icon,
}

/// Lit la liste. `None` si elle est illisible. Une appli mal décrite est seulement oubliée.
pub fn read(list: &[u8]) -> Option<Vec<Entry>> {
    #[derive(Deserialize)]
    struct List {
        format: u32,
        applis: Vec<serde_json::Value>,
    }
    let list: List = serde_json::from_slice(list).ok()?;
    (list.format == FORMAT).then(|| list.applis.into_iter().filter_map(entry).collect())
}

fn entry(value: serde_json::Value) -> Option<Entry> {
    #[derive(Deserialize)]
    struct Raw {
        id: String,
        nom: String,
        version: String,
        phrase: String,
        description: String,
        #[serde(default)]
        nouveau: String,
        #[serde(default)]
        couleur: String,
        taille: u64,
        sha256: String,
        #[serde(default)]
        internet: bool,
        icone: String,
    }
    let raw: Raw = serde_json::from_value(value).ok()?;
    let within = |text: &str, most| {
        (1..=most).contains(&text.chars().count()) && !text.contains(char::is_control)
    };
    // La version fait partie d'une adresse.
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b".-_".contains(&byte);
    let fine = is_valid_id(&raw.id)
        && within(&raw.nom, 20)
        && within(&raw.version, 20)
        && raw.version.bytes().all(plain)
        && within(&raw.phrase, 60)
        && within(&raw.description, 400)
        && (raw.nouveau.is_empty() || within(&raw.nouveau, 400))
        && (1..=LARGEST).contains(&raw.taille)
        && raw.sha256.len() == 64;
    fine.then_some(())?;
    Some(Entry {
        icon: Icon::from_svg(&raw.icone)?,
        paper: Paper(match raw.couleur.as_str() {
            "jaune" => YELLOW,
            "bleu" => BLUE,
            "rose" => PINK,
            _ => PALE,
        }),
        id: raw.id,
        name: raw.nom,
        version: raw.version,
        phrase: raw.phrase,
        description: raw.description,
        news: raw.nouveau,
        size: raw.taille,
        hash: raw.sha256.to_ascii_lowercase(),
        internet: raw.internet,
    })
}

/// Une appli du téléphone.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Ce que le magasin a noté en l'installant : [`STORE`], une adresse, ou rien.
    pub origin: String,
    pub internet: bool,
    pub icon: Icon,
}

/// Les applis d'un dossier, par ordre alphabétique.
pub fn installed(folder: &Path) -> Vec<Installed> {
    let read = |path: &Path| {
        let id = path.file_name()?.to_str().filter(|id| is_valid_id(id))?;
        let manifest = fs::read_to_string(path.join(MANIFEST)).ok()?;
        let manifest = Manifest::parse(&manifest).ok()?;
        Some(Installed {
            id: id.to_owned(),
            name: manifest.name,
            version: manifest.version,
            origin: fs::read_to_string(path.join("origine")).unwrap_or_default(),
            internet: manifest.internet,
            icon: Icon::from_svg(&fs::read_to_string(path.join(ICON)).ok()?)?,
        })
    };
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries.filter_map(|entry| read(&entry.path())).collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Où en est une appli de la liste. L'ordre est celui de l'écran.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Update,
    Missing,
    Installed,
}

impl State {
    pub fn of(entry: &Entry, installed: &[Installed]) -> Self {
        match installed.iter().find(|app| app.id == entry.id) {
            None => Self::Missing,
            Some(app) if app.origin == STORE && is_newer(&entry.version, &app.version) => {
                Self::Update
            }
            Some(_) => Self::Installed,
        }
    }
}

/// Compare « 1.10.0 » et « 1.9.0 » nombre par nombre.
fn is_newer(new: &str, old: &str) -> bool {
    let numbers = |version: &str| {
        let parts = version.split('.').map(str::parse::<u32>);
        let mut parts = parts.collect::<Result<Vec<_>, _>>().ok()?;
        while parts.last() == Some(&0) {
            parts.pop();
        }
        Some(parts)
    };
    match (numbers(new), numbers(old)) {
        (Some(new), Some(old)) => new > old,
        _ => new != old,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Une liste de ces applis : identifiant, nom, version, couleur et icône.
    pub fn invented(apps: &[(&str, &str, &str, &str, &str)]) -> String {
        let apps = apps.iter().map(|(id, name, version, color, icon)| {
            let (phrase, description) = match *id {
                "meteo" => (
                    "Le ciel de tes villes, en affiche.",
                    "Le temps qu'il fait dans tes villes : une affiche qui change avec le ciel, \
                     24 heures et 7 jours.",
                ),
                _ => (
                    "De grosses touches et un ruban.",
                    "Elle compte, et s'en souvient.",
                ),
            };
            serde_json::json!({
                "id": id, "nom": name, "version": version, "phrase": phrase,
                "description": description, "couleur": color, "icone": icon,
                "nouveau": "Le ruban garde 50 calculs au lieu de 20.",
                "taille": 1_234_567, "sha256": "0".repeat(64), "internet": *id == "meteo",
            })
        });
        let apps: Vec<_> = apps.collect();
        serde_json::json!({ "format": 1, "applis": apps }).to_string()
    }

    #[test]
    fn a_strange_entry_does_not_hide_the_others() {
        let icon = r#"<path d="M4 6h16"/>"#;
        let fine = ("jeu", "Jeu", "1.0.0", "jaune", icon);
        let list = invented(&[
            fine,
            ("../jeu", "Jeu", "1", "", icon),
            ("jeu", "Jeu", "../1", "", icon),
            ("jeu", "", "1", "", icon),
            ("jeu", "Jeu", "1", "", "rien"),
        ]);
        assert_eq!(read(list.as_bytes()).map(|list| list.len()), Some(1));
        assert!(read(b"<html>").is_none());
        let future = list.replace("\"format\":1", "\"format\":2");
        assert!(read(future.as_bytes()).is_none());
    }

    #[test]
    fn versions_are_numbers() {
        assert!(is_newer("1.10.0", "1.9.0") && is_newer("1.1.0", "1"));
        assert!(!is_newer("1.0.0", "1") && !is_newer("1.0.0", "1.0.1"));
        assert!(is_newer("b", "a") && !is_newer("a", "a"));
    }
}

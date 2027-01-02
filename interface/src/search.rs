//! Chercher une appli ou un réglage par les premières lettres de son nom.

use appli::icons::{self, Icon};

use crate::{
    app::Place,
    desk::Entry,
    phone::{Errand, Stop},
};

/// Un réglage qui se trouve par son nom.
pub struct Setting {
    pub name: &'static str,
    /// Le groupe des réglages où il est rangé.
    pub group: &'static str,
    pub icon: Icon,
    pub errand: Errand,
}

const fn setting(name: &'static str, group: &'static str, icon: Icon, errand: Errand) -> Setting {
    Setting {
        name,
        group,
        icon,
        errand,
    }
}

const SEE: &str = "Voir et entendre";
const PROTECT: &str = "Protéger";
const PHONE: &str = "Ce téléphone";

/// Tout ce qui se règle, dans l'ordre des Réglages.
pub static SETTINGS: [Setting; 18] = [
    setting(
        "Wi-Fi",
        "Se connecter",
        icons::WIFI,
        Errand::Settings(Place::Wifi),
    ),
    setting(
        "Réseau mobile, carte SIM",
        "Se connecter",
        icons::SIM,
        Errand::Settings(Place::Mobile),
    ),
    setting("Écran", SEE, icons::SUN, Errand::Settings(Place::Display)),
    setting(
        "Luminosité",
        SEE,
        icons::SUN,
        Errand::Settings(Place::Display),
    ),
    setting(
        "Couleurs, jour et nuit",
        SEE,
        icons::SUN,
        Errand::Settings(Place::Display),
    ),
    setting(
        "Taille du texte",
        SEE,
        icons::SUN,
        Errand::Settings(Place::Display),
    ),
    setting(
        "Mise en veille",
        SEE,
        icons::MOON,
        Errand::Settings(Place::Sleep),
    ),
    setting(
        "Son et volume",
        SEE,
        icons::SOUND,
        Errand::Settings(Place::Sound),
    ),
    setting(
        "Vibration",
        SEE,
        icons::VIBRATION,
        Errand::Settings(Place::Sound),
    ),
    setting(
        "Code de verrouillage",
        PROTECT,
        icons::LOCK,
        Errand::Settings(Place::Code),
    ),
    setting(
        "Accès des applis",
        PROTECT,
        icons::PERSON,
        Errand::Settings(Place::Access),
    ),
    setting(
        "Micro et internet",
        PROTECT,
        icons::PERSON,
        Errand::Settings(Place::Access),
    ),
    setting(
        "Version et mise à jour",
        PHONE,
        icons::RUSTINE,
        Errand::Settings(Place::Version),
    ),
    setting("Journal", PHONE, icons::JOURNAL, Errand::Journal),
    setting(
        "Batterie",
        PHONE,
        icons::BATTERY,
        Errand::Settings(Place::Battery),
    ),
    setting(
        "Stockage",
        PHONE,
        icons::BATTERY,
        Errand::Settings(Place::Battery),
    ),
    setting(
        "Redémarrer",
        PHONE,
        icons::REBOOT,
        Errand::Stop(Stop::Reboot),
    ),
    setting(
        "Éteindre",
        PHONE,
        icons::POWER_OFF,
        Errand::Stop(Stop::PowerOff),
    ),
];

/// Lettres sans accents ni majuscules. Chacune garde sa place, pour savoir quoi souligner.
fn fold(text: &str) -> Vec<char> {
    let plain = |c: char| match c.to_lowercase().next().unwrap_or(c) {
        'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' => 'i',
        'ô' | 'ö' | 'ó' | 'õ' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ÿ' => 'y',
        '’' => '\'',
        '-' => ' ',
        c => c,
    };
    text.chars().map(plain).collect()
}

/// Où ces lettres sont dans un nom : d'abord le début du nom, puis celui d'un mot, puis le reste.
/// Ni les espaces ni les traits d'union ne comptent : « wifi » trouve « Wi-Fi ».
fn rank(name: &str, wanted: &[char]) -> Option<(u8, Mark)> {
    let name = fold(name);
    let letters = name.iter().copied().enumerate();
    let letters: Vec<_> = letters.filter(|(_, c)| c.is_alphanumeric()).collect();
    let found = letters.windows(wanted.len());
    let found = found.filter(|window| window.iter().map(|(_, c)| c).eq(wanted));
    found
        .filter_map(|window| {
            let (start, end) = (window.first()?.0, window.last()?.0);
            let before = start.checked_sub(1).and_then(|index| name.get(index));
            let class = match before {
                None => 0,
                Some(c) if !c.is_alphanumeric() => 1,
                Some(_) => 2,
            };
            Some((class, (start, end - start + 1)))
        })
        .min()
}

/// Première lettre trouvée dans un nom, et nombre de lettres à souligner.
type Mark = (usize, usize);

/// Ce qui correspond, le mieux d'abord.
fn best<'a, T>(all: &'a [T], name: impl Fn(&T) -> &str, wanted: &[char]) -> Vec<(&'a T, Mark)> {
    let ranked = all.iter().filter_map(|x| Some((x, rank(name(x), wanted)?)));
    let mut ranked: Vec<_> = ranked.collect();
    ranked.sort_by_key(|(_, rank)| *rank);
    ranked.into_iter().map(|(x, (_, mark))| (x, mark)).collect()
}

/// Applis et réglages trouvés, avec la place des lettres dans leur nom.
pub struct Found<'a> {
    pub apps: Vec<(&'a Entry, Mark)>,
    pub settings: Vec<(&'static Setting, Mark)>,
}

/// Cherche ces lettres. `None` si rien n'est écrit.
pub fn search<'a>(entries: &'a [Entry], text: &str) -> Option<Found<'a>> {
    let mut wanted = fold(text);
    wanted.retain(|c| c.is_alphanumeric());
    if wanted.is_empty() {
        return None;
    }
    Some(Found {
        apps: best(entries, |entry| &entry.name, &wanted),
        settings: best(&SETTINGS, |setting| setting.name, &wanted),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::Family;

    fn names(text: &str) -> Vec<String> {
        let names = ["Lecture", "Réveil", "Bloc-notes", "Réglages", "Météo"];
        let entries: Vec<_> = (names.iter().enumerate())
            .map(|(app, name)| Entry {
                key: (*name).to_owned(),
                name: (*name).to_owned(),
                icon: icons::MUSIC,
                family: Family::Daily,
                running: false,
                app,
            })
            .collect();
        search(&entries, text).map_or_else(Vec::new, |found| {
            let apps = found.apps.iter().map(|(entry, _)| entry.name.clone());
            let settings = found.settings.iter().map(|(s, _)| s.name.to_owned());
            apps.chain(settings).collect()
        })
    }

    #[test]
    fn accents_and_capitals_do_not_matter_and_beginnings_come_first() {
        assert!(names("re").starts_with(&["Réveil", "Réglages", "Lecture"].map(str::to_owned)));
        assert!(names("re").contains(&"Redémarrer".to_owned()));
        assert_eq!(names("RÉV"), ["Réveil"]);
        assert_eq!(names("notes"), ["Bloc-notes"]);
        assert_eq!(names("bloc n"), ["Bloc-notes"]);
        assert_eq!(names("ecr"), ["Écran"]);
        assert_eq!(names("texte"), ["Taille du texte"]);
        assert_eq!(names("wifi"), ["Wi-Fi"]);
        assert_eq!(names("wi-f"), ["Wi-Fi"]);
        assert_eq!(names("mise a jour"), ["Version et mise à jour"]);
        assert_eq!(rank("Wi-Fi", &['w', 'i', 'f']), Some((0, (0, 4))));
        assert!(names("  ").is_empty() && names("zzz").is_empty());
    }
}

//! Réglages d'une carte son ALSA (`/dev/snd/controlC0`) : volumes, interrupteurs, chemins.
//!
//! Structures de `include/uapi/sound/asound.h`.

use std::{
    ffi::{c_int, c_long},
    fs::File,
    io,
    os::fd::AsRawFd,
    path::Path,
};

/// Nom d'un réglage (`struct snd_ctl_elem_id`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Id {
    number: u32,
    interface: c_int,
    device: u32,
    subdevice: u32,
    name: [u8; 44],
    index: u32,
}

const NO_ID: Id = Id {
    number: 0,
    interface: 0,
    device: 0,
    subdevice: 0,
    name: [0; 44],
    index: 0,
};

/// `struct snd_ctl_elem_list`.
#[repr(C)]
struct List {
    offset: u32,
    space: u32,
    used: u32,
    count: u32,
    ids: *mut Id,
    reserved: [u8; 50],
}

/// Bornes d'un nombre, ou noms d'un choix. L'union du noyau fait 128 octets.
#[repr(C)]
#[derive(Clone, Copy)]
union Details {
    integer: [c_long; 3],
    choice: Choice,
    bytes: [u8; 128],
    align: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Choice {
    items: u32,
    item: u32,
    name: [u8; 64],
}

/// `struct snd_ctl_elem_info`.
#[repr(C)]
struct Info {
    id: Id,
    kind: c_int,
    access: u32,
    count: u32,
    owner: c_int,
    details: Details,
    reserved: [u8; 64],
}

#[repr(C)]
union Data {
    integers: [c_long; 128],
    choices: [u32; 128],
    align: u64,
}

/// `struct snd_ctl_elem_value`.
#[repr(C)]
struct Value {
    id: Id,
    indirect: u32,
    data: Data,
    reserved: [u8; 128],
}

// Les ioctl copient exactement ces tailles : une erreur ici écraserait la pile.
const _: () = assert!(size_of::<Id>() == 64 && size_of::<Info>() == 272);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<List>() == 72 && size_of::<Value>() == 712);

mod ioctl {
    use super::{Info, List, Value};
    nix::ioctl_readwrite!(list, b'U', 0x10, List);
    nix::ioctl_readwrite!(info, b'U', 0x11, Info);
    nix::ioctl_readwrite!(read, b'U', 0x12, Value);
    nix::ioctl_readwrite!(write, b'U', 0x13, Value);
}

/// Ce que vaut un réglage, et ce qu'il peut valoir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    /// Interrupteurs.
    Switch(Vec<bool>),
    /// Nombres, et leurs bornes.
    Number {
        /// Un par voie.
        values: Vec<i64>,
        /// Le plus petit et le plus grand.
        range: (i64, i64),
    },
    /// Un choix parmi plusieurs.
    Choice {
        /// Numéros choisis.
        chosen: Vec<u32>,
        /// Noms possibles.
        names: Vec<String>,
    },
    /// Données, ou valeur illisible.
    Other,
}

/// Un réglage de la carte.
#[derive(Clone, Debug)]
pub struct Control {
    /// Son numéro dans la carte.
    pub number: u32,
    /// Son nom, en anglais.
    pub name: String,
    /// Ce qu'il vaut.
    pub setting: Setting,
}

impl Control {
    /// Une ligne, lisible et facile à relire par programme.
    #[must_use]
    pub fn line(&self) -> String {
        let join = |values: Vec<String>| values.join(",");
        let value = match &self.setting {
            Setting::Switch(values) => {
                let words = values.iter().map(|on| if *on { "oui" } else { "non" });
                join(words.map(str::to_owned).collect())
            }
            Setting::Number { values, range } => {
                let values = join(values.iter().map(ToString::to_string).collect());
                format!("{values} [{} à {}]", range.0, range.1)
            }
            Setting::Choice { chosen, names } => {
                let name = |index: &u32| {
                    let index = usize::try_from(*index).ok();
                    index.and_then(|index| names.get(index)).cloned()
                };
                let chosen = chosen.iter().filter_map(name).collect();
                format!("{} ({})", join(chosen), names.join(" | "))
            }
            Setting::Other => "?".to_owned(),
        };
        format!("{:>4} {} = {value}", self.number, self.name)
    }
}

/// Texte terminé par un zéro.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0);
    String::from_utf8_lossy(bytes.get(..end.unwrap_or(bytes.len())).unwrap_or_default()).into()
}

/// Une carte ouverte, pour choisir ce que valent ses réglages.
pub struct Mixer {
    file: File,
    ids: Vec<Id>,
}

impl Mixer {
    /// Ouvre la carte et relève les noms de ses réglages.
    ///
    /// # Errors
    ///
    /// Si la carte est absente ou refuse de répondre.
    pub fn open(device: &Path) -> io::Result<Self> {
        let file = File::open(device)?;
        let ids = ids(&file)?;
        Ok(Self { file, ids })
    }

    /// Met le réglage `name` sur le choix `wanted`, désigné par son nom. Renvoie faux si la
    /// carte n'a pas ce réglage ou pas ce choix.
    ///
    /// # Errors
    ///
    /// Si la carte refuse le changement.
    pub fn choose(&self, name: &str, wanted: &str) -> io::Result<bool> {
        let Some(id) = self.ids.iter().find(|id| text(&id.name) == name) else {
            return Ok(false);
        };
        let Setting::Choice { names, .. } = setting(&self.file, *id)? else {
            return Ok(false);
        };
        let Some(index) = names.iter().position(|known| known == wanted) else {
            return Ok(false);
        };
        let mut value = Value {
            id: *id,
            indirect: 0,
            data: Data { integers: [0; 128] },
            reserved: [0; 128],
        };
        let mut choices = [0; 128];
        if let Some(first) = choices.first_mut() {
            *first = u32::try_from(index).map_err(io::Error::other)?;
        }
        value.data.choices = choices;
        // SAFETY: le descripteur est ouvert et `value` a la taille attendue.
        unsafe { ioctl::write(self.file.as_raw_fd(), &raw mut value) }?;
        Ok(true)
    }
}

/// Tous les réglages d'une carte.
///
/// # Errors
///
/// Si la carte est absente ou refuse de répondre.
pub fn all(device: &Path) -> io::Result<Vec<Control>> {
    let file = File::open(device)?;
    let ids = ids(&file)?;
    Ok(ids.into_iter().map(|id| read(&file, id)).collect())
}

fn ids(file: &File) -> io::Result<Vec<Id>> {
    let mut list = List {
        offset: 0,
        space: 0,
        used: 0,
        count: 0,
        ids: std::ptr::null_mut(),
        reserved: [0; 50],
    };
    // SAFETY: le descripteur est ouvert, `list` a la taille attendue, et `space` à 0 interdit
    // au noyau d'écrire des noms.
    unsafe { ioctl::list(file.as_raw_fd(), &raw mut list) }?;
    let count = usize::try_from(list.count).map_err(io::Error::other)?;
    let mut ids = vec![NO_ID; count.min(4096)];
    list.space = u32::try_from(ids.len()).map_err(io::Error::other)?;
    list.ids = ids.as_mut_ptr();
    // SAFETY: `ids` a bien `space` places, et vit jusqu'après l'appel.
    unsafe { ioctl::list(file.as_raw_fd(), &raw mut list) }?;
    let used = usize::try_from(list.used).map_err(io::Error::other)?;
    ids.truncate(used);
    Ok(ids)
}

fn read(file: &File, id: Id) -> Control {
    Control {
        number: id.number,
        name: text(&id.name),
        setting: setting(file, id).unwrap_or(Setting::Other),
    }
}

// Un `long` fait 32 bits sur le téléphone, et déjà 64 sur un ordinateur.
#[allow(clippy::useless_conversion)]
fn setting(file: &File, id: Id) -> io::Result<Setting> {
    let mut info = Info {
        id,
        kind: 0,
        access: 0,
        count: 0,
        owner: 0,
        details: Details { bytes: [0; 128] },
        reserved: [0; 64],
    };
    // SAFETY: le descripteur est ouvert et `info` a la taille attendue.
    unsafe { ioctl::info(file.as_raw_fd(), &raw mut info) }?;
    let mut value = Value {
        id,
        indirect: 0,
        data: Data { integers: [0; 128] },
        reserved: [0; 128],
    };
    // SAFETY: le descripteur est ouvert et `value` a la taille attendue.
    unsafe { ioctl::read(file.as_raw_fd(), &raw mut value) }?;
    let count = usize::try_from(info.count).map_err(io::Error::other)?;
    // SAFETY: toutes les variantes sont des entiers, valides pour n'importe quels octets, et
    // l'union était entièrement à zéro avant l'appel.
    let (integers, choices) = unsafe { (value.data.integers, value.data.choices) };
    let integers = integers.into_iter().take(count).map(i64::from);
    Ok(match info.kind {
        1 => Setting::Switch(integers.map(|value| value != 0).collect()),
        2 => {
            // SAFETY: comme ci-dessus.
            let [low, high, _] = unsafe { info.details.integer };
            Setting::Number {
                values: integers.collect(),
                range: (i64::from(low), i64::from(high)),
            }
        }
        3 => Setting::Choice {
            chosen: choices.into_iter().take(count).collect(),
            names: names(file, &mut info)?,
        },
        _ => Setting::Other,
    })
}

/// Noms d'un choix, demandés un par un.
fn names(file: &File, info: &mut Info) -> io::Result<Vec<String>> {
    // SAFETY: des entiers, valides pour n'importe quels octets.
    let items = unsafe { info.details.choice }.items.min(256);
    let mut names = Vec::new();
    for item in 0..items {
        info.details = Details { bytes: [0; 128] };
        info.details.choice.item = item;
        // SAFETY: le descripteur est ouvert et `info` a la taille attendue.
        unsafe { ioctl::info(file.as_raw_fd(), &raw mut *info) }?;
        // SAFETY: des octets, tous valides.
        names.push(text(&unsafe { info.details.choice }.name));
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_readable() {
        let line = |setting| {
            let name = "Ampli".to_owned();
            Control {
                number: 7,
                name,
                setting,
            }
            .line()
        };
        assert_eq!(
            line(Setting::Switch(vec![true, false])),
            "   7 Ampli = oui,non"
        );
        let number = Setting::Number {
            values: vec![3],
            range: (0, 15),
        };
        assert_eq!(line(number), "   7 Ampli = 3 [0 à 15]");
        let choice = Setting::Choice {
            chosen: vec![1],
            names: vec!["Off".to_owned(), "On".to_owned()],
        };
        assert_eq!(line(choice), "   7 Ampli = On (Off | On)");
        assert_eq!(text(b"abc\0def"), "abc");
        assert_eq!(text(b"abc"), "abc");
    }
}

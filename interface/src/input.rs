//! Tactile et boutons, lus dans `/dev/input/event*`.
//!
//! Le décodage ne dépend d'aucun périphérique : il transforme les événements bruts
//! du noyau en touchers, levers de doigt et boutons.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd},
        unix::fs::OpenOptionsExt,
    },
};

use nix::libc::{O_NONBLOCK, c_ulong};

use crate::log::log;

/// Nombre de doigts suivis. Le contrôleur du Wiko en gère 10.
pub const FINGERS: usize = 10;

/// Un événement est précédé d'une date : deux entiers longs, qu'on ignore.
///
/// On lit les octets à la main, car la structure de la libc peut avoir une date
/// plus large que celle du noyau sur ARM 32 bits.
const TIME_BYTES: usize = 2 * size_of::<c_ulong>();
const EVENT_BYTES: usize = TIME_BYTES + 8;

// Types et codes de `linux/input-event-codes.h`.
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const SYN_MT_REPORT: u16 = 2;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_POWER: u16 = 116;
const BTN_TOUCH: u16 = 0x14a;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

/// Boutons du téléphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Power,
    VolumeUp,
    VolumeDown,
}

/// Ce que l'utilisateur vient de faire. Les positions vont de 0 à 1 (exclu) en 65536es.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Touch { finger: usize, x: u32, y: u32 },
    Release { finger: usize },
    Button { button: Button, pressed: bool },
}

#[derive(Clone, Copy, Debug, Default)]
struct Finger {
    x: u32,
    y: u32,
    down: bool,
    moved: bool,
}

/// Reconstitue les gestes, avec les deux protocoles du noyau.
///
/// - B (`mtk-tpd`) : chaque doigt a une case numérotée, seuls les changements arrivent.
/// - A (`ft6436u`) : chaque relevé décrit tous les doigts posés, séparés par
///   `SYN_MT_REPORT`. Un doigt absent du relevé est levé.
#[derive(Debug)]
struct Decoder {
    /// Plus grandes coordonnées annoncées par l'écran tactile.
    max: (u32, u32),
    fingers: [Finger; FINGERS],
    /// Protocole B : case en cours.
    slot: usize,
    /// Vrai dès qu'un séparateur du protocole A est vu.
    anonymous: bool,
    /// Protocole A : doigt en cours de description, et son numéro s'il en a un.
    contact: Finger,
    contact_id: Option<usize>,
    /// Protocole A : ce doigt est annoncé comme levé.
    contact_lifted: bool,
    /// Protocole A : doigts vus dans ce relevé.
    seen: [bool; FINGERS],
}

impl Decoder {
    fn new(max: (u32, u32)) -> Self {
        Self {
            max,
            fingers: [Finger::default(); FINGERS],
            slot: 0,
            anonymous: false,
            contact: Finger::default(),
            contact_id: None,
            contact_lifted: false,
            seen: [false; FINGERS],
        }
    }

    /// Traite un événement brut et ajoute à `out` les gestes qui en découlent.
    fn feed(&mut self, kind: u16, code: u16, value: i32, out: &mut Vec<Event>) {
        match (kind, code) {
            (EV_ABS, ABS_MT_SLOT) => self.slot = usize::try_from(value).unwrap_or(FINGERS),
            (EV_ABS, ABS_MT_TRACKING_ID) => {
                self.contact_id = usize::try_from(value).ok();
                self.contact_lifted = value < 0;
                self.update(|f| (f.down, f.moved) = (value >= 0, true));
            }
            (EV_ABS, ABS_MT_POSITION_X) => {
                let x = scale(value, self.max.0);
                self.update(|f| (f.x, f.moved) = (x, true));
            }
            (EV_ABS, ABS_MT_POSITION_Y) => {
                let y = scale(value, self.max.1);
                self.update(|f| (f.y, f.moved) = (y, true));
            }
            (EV_SYN, SYN_MT_REPORT) => self.end_contact(),
            (EV_SYN, SYN_REPORT) => self.report(out),
            (EV_KEY, BTN_TOUCH) if value == 0 => {
                for finger in &mut self.fingers {
                    finger.moved |= finger.down;
                    finger.down = false;
                }
            }
            (EV_KEY, KEY_POWER | KEY_VOLUMEUP | KEY_VOLUMEDOWN) if matches!(value, 0 | 1) => {
                let button = match code {
                    KEY_POWER => Button::Power,
                    KEY_VOLUMEUP => Button::VolumeUp,
                    _ => Button::VolumeDown,
                };
                out.push(Event::Button {
                    button,
                    pressed: value == 1,
                });
            }
            _ => {}
        }
    }

    /// Modifie le doigt décrit. Un numéro de case trop grand est ignoré.
    fn update(&mut self, change: impl Fn(&mut Finger)) {
        change(&mut self.contact);
        if !self.anonymous
            && let Some(finger) = self.fingers.get_mut(self.slot)
        {
            change(finger);
        }
    }

    /// Protocole A : range le doigt qui vient d'être décrit.
    fn end_contact(&mut self) {
        if !self.anonymous {
            // Le premier doigt avait été pris pour une case du protocole B.
            self.anonymous = true;
            self.fingers = [Finger::default(); FINGERS];
        }
        let contact = std::mem::take(&mut self.contact);
        let id = self.contact_id.take();
        let lifted = std::mem::take(&mut self.contact_lifted);
        // Un séparateur sans position signifie « aucun doigt ».
        if !contact.moved || lifted {
            return;
        }
        // Le numéro évite de confondre deux doigts quand l'un se lève.
        let order = self.seen.iter().filter(|seen| **seen).count();
        let number = id.filter(|id| *id < FINGERS).unwrap_or(order);
        if let (Some(finger), Some(seen)) =
            (self.fingers.get_mut(number), self.seen.get_mut(number))
        {
            *finger = Finger {
                down: true,
                ..contact
            };
            *seen = true;
        }
    }

    fn report(&mut self, out: &mut Vec<Event>) {
        if self.anonymous {
            for (finger, seen) in self.fingers.iter_mut().zip(std::mem::take(&mut self.seen)) {
                if !seen {
                    finger.moved |= finger.down;
                    finger.down = false;
                }
            }
        }
        for (number, finger) in self.fingers.iter_mut().enumerate() {
            if !std::mem::take(&mut finger.moved) {
                continue;
            }
            out.push(if finger.down {
                Event::Touch {
                    finger: number,
                    x: finger.x,
                    y: finger.y,
                }
            } else {
                Event::Release { finger: number }
            });
        }
    }
}

/// Ramène une coordonnée à une fraction de l'écran, en 65536es.
fn scale(value: i32, max: u32) -> u32 {
    let value = u64::from(u32::try_from(value).unwrap_or(0).min(max));
    u32::try_from((value << 16) / (u64::from(max) + 1)).unwrap_or(0)
}

/// Étendue d'un axe (`struct input_absinfo`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

mod ioctl {
    use super::{ABS_MT_POSITION_X, ABS_MT_POSITION_Y, AbsInfo};
    nix::ioctl_read!(axis_x, b'E', 0x40 + ABS_MT_POSITION_X, AbsInfo);
    nix::ioctl_read!(axis_y, b'E', 0x40 + ABS_MT_POSITION_Y, AbsInfo);
}

/// Un périphérique d'entrée ouvert.
struct Source {
    name: String,
    file: File,
    decoder: Decoder,
}

/// Tous les périphériques d'entrée du téléphone.
#[derive(Default)]
pub struct Inputs {
    sources: Vec<Source>,
    /// Périphériques déjà signalés comme illisibles, pour ne pas répéter l'erreur.
    failed: Vec<String>,
}

impl Inputs {
    /// Ouvre les périphériques apparus depuis le dernier appel.
    ///
    /// Le tactile du Wiko n'existe qu'une seconde environ après le lancement de l'init.
    pub fn rescan(&mut self) {
        let fresh: Vec<String> = fs::read_dir("/sys/class/input")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with("event"))
            .filter(|name| !self.sources.iter().any(|s| s.name == *name))
            .collect();
        self.failed.retain(|name| fresh.contains(name));
        if fresh.is_empty() {
            return;
        }
        for name in fresh {
            match open(&name) {
                Ok(source) => self.sources.push(source),
                // Sans devtmpfs, l'init crée le fichier un peu plus tard : on réessaiera.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) if !self.failed.contains(&name) => {
                    log(&format!("entree {name} : {e}"));
                    self.failed.push(name);
                }
                Err(_) => {}
            }
        }
    }

    /// Descripteurs à surveiller pour savoir quand lire.
    pub fn descriptors(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.sources.iter().map(|source| source.file.as_fd())
    }

    /// Lit tout ce qui est disponible, sans attendre.
    pub fn read(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        self.sources
            .retain_mut(|source| match drain(source, &mut events) {
                Ok(()) => true,
                Err(e) => {
                    log(&format!("entree {} perdue : {e}", source.name));
                    false
                }
            });
        events
    }
}

fn open(name: &str) -> io::Result<Source> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(format!("/dev/input/{name}"))?;
    let (mut x, mut y) = (AbsInfo::default(), AbsInfo::default());
    // SAFETY: le descripteur est ouvert et `AbsInfo` a la taille exacte que l'ioctl
    // remplit (elle fait partie de son numéro). Tous ses champs sont des entiers.
    let touch = unsafe {
        ioctl::axis_x(file.as_raw_fd(), &raw mut x)
            .and_then(|_| ioctl::axis_y(file.as_raw_fd(), &raw mut y))
    };
    let max = |axis: AbsInfo| u32::try_from(axis.maximum).unwrap_or(0);
    let max = (max(x), max(y));
    let label =
        fs::read_to_string(format!("/sys/class/input/{name}/device/name")).unwrap_or_default();
    let size = match touch {
        Ok(_) if max.0 > 0 && max.1 > 0 => format!(", tactile {}x{}", max.0, max.1),
        _ => String::new(),
    };
    log(&format!("entree {name} : {}{size}", label.trim()));
    Ok(Source {
        name: name.to_owned(),
        file,
        decoder: Decoder::new(max),
    })
}

fn drain(source: &mut Source, events: &mut Vec<Event>) -> io::Result<()> {
    let mut buffer = [0; EVENT_BYTES * 64];
    loop {
        let length = match source.file.read(&mut buffer) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(length) => length,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let complete = length / EVENT_BYTES;
        for raw in buffer.as_chunks::<EVENT_BYTES>().0.iter().take(complete) {
            if let Some((kind, code, value)) = parse(raw) {
                source.decoder.feed(kind, code, value, events);
            }
        }
    }
}

/// Découpe un événement brut : type, code et valeur, après la date.
fn parse(raw: &[u8]) -> Option<(u16, u16, i32)> {
    let (kind, rest) = raw.get(TIME_BYTES..)?.split_first_chunk()?;
    let (code, rest) = rest.split_first_chunk()?;
    Some((
        u16::from_ne_bytes(*kind),
        u16::from_ne_bytes(*code),
        i32::from_ne_bytes(*rest.first_chunk()?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: (u16, u16) = (EV_ABS, ABS_MT_POSITION_X);
    const Y: (u16, u16) = (EV_ABS, ABS_MT_POSITION_Y);
    const ID: (u16, u16) = (EV_ABS, ABS_MT_TRACKING_ID);
    const SLOT: (u16, u16) = (EV_ABS, ABS_MT_SLOT);
    const NEXT: (u16, u16) = (EV_SYN, SYN_MT_REPORT);
    const END: (u16, u16) = (EV_SYN, SYN_REPORT);

    fn feed(decoder: &mut Decoder, raw: &[((u16, u16), i32)]) -> Vec<Event> {
        let mut out = Vec::new();
        for ((kind, code), value) in raw {
            decoder.feed(*kind, *code, *value, &mut out);
        }
        out
    }

    /// Écran de 256 sur 256 : une unité vaut 256 en 65536es.
    fn decoder() -> Decoder {
        Decoder::new((255, 255))
    }

    fn touch(finger: usize, x: u32, y: u32) -> Event {
        Event::Touch {
            finger,
            x: x * 256,
            y: y * 256,
        }
    }

    #[test]
    fn numbered_fingers_keep_unrepeated_coordinates() {
        let mut d = decoder();
        let first = [
            (SLOT, 0),
            (ID, 7),
            (X, 10),
            (Y, 20),
            (SLOT, 1),
            (ID, 8),
            (X, 30),
            (Y, 40),
            (END, 0),
        ];
        assert_eq!(feed(&mut d, &first), [touch(0, 10, 20), touch(1, 30, 40)]);
        // Le noyau ne répète pas ce qui n'a pas changé.
        assert_eq!(feed(&mut d, &[(Y, 41), (END, 0)]), [touch(1, 30, 41)]);
        assert_eq!(
            feed(&mut d, &[(SLOT, 0), (ID, -1), (END, 0)]),
            [Event::Release { finger: 0 }]
        );
        assert_eq!(feed(&mut d, &[(ID, 9), (END, 0)]), [touch(0, 10, 20)]);
    }

    #[test]
    fn anonymous_fingers_are_released_by_number() {
        let mut d = decoder();
        let down = [(ID, 0), (X, 1), (Y, 2), (NEXT, 0), (END, 0)];
        assert_eq!(feed(&mut d, &down), [touch(0, 1, 2)]);
        assert_eq!(
            feed(&mut d, &[(ID, -1), (NEXT, 0), (END, 0)]),
            [Event::Release { finger: 0 }]
        );
        assert_eq!(feed(&mut d, &down), [touch(0, 1, 2)]);
    }

    #[test]
    fn anonymous_fingers_are_released_when_absent() {
        let mut d = decoder();
        let two = [
            (X, 1),
            (Y, 2),
            (NEXT, 0),
            (X, 3),
            (Y, 4),
            (NEXT, 0),
            (END, 0),
        ];
        assert_eq!(feed(&mut d, &two), [touch(0, 1, 2), touch(1, 3, 4)]);
        assert_eq!(
            feed(&mut d, &[(X, 5), (Y, 6), (NEXT, 0), (END, 0)]),
            [touch(0, 5, 6), Event::Release { finger: 1 }]
        );
        assert_eq!(
            feed(&mut d, &[(NEXT, 0), (END, 0)]),
            [Event::Release { finger: 0 }]
        );
    }

    #[test]
    fn anonymous_fingers_keep_their_number_when_another_leaves() {
        let mut d = decoder();
        let two = [
            (ID, 0),
            (X, 1),
            (Y, 2),
            (NEXT, 0),
            (ID, 1),
            (X, 3),
            (Y, 4),
            (NEXT, 0),
            (END, 0),
        ];
        assert_eq!(feed(&mut d, &two), [touch(0, 1, 2), touch(1, 3, 4)]);
        assert_eq!(
            feed(&mut d, &[(ID, 1), (X, 3), (Y, 5), (NEXT, 0), (END, 0)]),
            [Event::Release { finger: 0 }, touch(1, 3, 5)]
        );
        // Dernier doigt levé, comme le pilote Focaltech du Wiko.
        let up = [((EV_KEY, BTN_TOUCH), 0), (NEXT, 0), (END, 0)];
        assert_eq!(feed(&mut d, &up), [Event::Release { finger: 1 }]);
        assert_eq!(feed(&mut d, &up), []);
    }

    #[test]
    fn hostile_values_are_ignored_or_clamped() {
        let mut d = decoder();
        assert_eq!(feed(&mut d, &[(SLOT, 99), (ID, 1), (X, 1), (END, 0)]), []);
        assert_eq!(feed(&mut d, &[(SLOT, -1), (ID, 1), (X, 1), (END, 0)]), []);
        assert_eq!(
            feed(
                &mut d,
                &[(SLOT, 0), (ID, 1), (X, i32::MAX), (Y, -5), (END, 0)]
            ),
            [touch(0, 255, 0)]
        );
        assert_eq!(scale(5, 0), 0);
    }

    #[test]
    fn buttons_ignore_autorepeat() {
        let key = (EV_KEY, KEY_VOLUMEUP);
        let button = |pressed| Event::Button {
            button: Button::VolumeUp,
            pressed,
        };
        assert_eq!(
            feed(&mut decoder(), &[(key, 1), (key, 2), (key, 0)]),
            [button(true), button(false)]
        );
    }

    #[test]
    fn parses_raw_events_after_the_date() {
        let mut raw = vec![0xee; TIME_BYTES];
        raw.extend(EV_ABS.to_ne_bytes());
        raw.extend(ABS_MT_POSITION_X.to_ne_bytes());
        raw.extend((-3_i32).to_ne_bytes());
        assert_eq!(parse(&raw), Some((EV_ABS, ABS_MT_POSITION_X, -3)));
        assert_eq!(parse(raw.get(1..).unwrap_or_default()), None);
    }
}

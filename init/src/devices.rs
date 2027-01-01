//! Création de `/dev` à la main pour les noyaux sans `devtmpfs`.
//!
//! Le noyau décrit chaque périphérique dans `/sys/dev/{char,block}/M:m/uevent`.

use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::{DirBuilderExt, symlink},
    path::{Component, Path},
    thread,
    time::Duration,
};

use nix::{
    errno::Errno,
    sys::stat::{Mode, SFlag, makedev, mknod, umask},
};

use crate::log::log;

/// Un périphérique tel que décrit par un fichier `uevent`.
#[derive(Debug, PartialEq, Eq)]
struct Device<'a> {
    name: &'a str,
    major: u32,
    minor: u32,
    mode: u32,
}

impl<'a> Device<'a> {
    /// Lit un fichier `uevent`. Renvoie `None` s'il est incomplet ou si le nom
    /// ferait sortir de `/dev`.
    fn parse(uevent: &'a str) -> Option<Self> {
        let field = |key: &str| {
            uevent
                .lines()
                .filter_map(|line| line.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        };
        let name = field("DEVNAME")?;
        let relative = Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if name.is_empty() || !relative {
            return None;
        }
        Some(Self {
            name,
            major: field("MAJOR")?.parse().ok()?,
            minor: field("MINOR")?.parse().ok()?,
            // Le noyau écrit « 0666 » en octal ; absent = réservé à root.
            mode: field("DEVMODE")
                .and_then(|m| u32::from_str_radix(m, 8).ok())
                .map_or(0o600, |m| m & 0o777),
        })
    }
}

/// Crée un nœud pour chaque périphérique connu du noyau et renvoie leur nombre.
pub fn populate() -> usize {
    // Sans cela, le masque 022 de PID 1 retirerait l'écriture à /dev/null.
    let previous_mask = umask(Mode::empty());
    let mut created = 0;
    for (dir, kind) in [
        ("/sys/dev/char", SFlag::S_IFCHR),
        ("/sys/dev/block", SFlag::S_IFBLK),
    ] {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) => {
                log(&format!("lecture de {dir} : {e}"));
                continue;
            }
        };
        for entry in entries.flatten() {
            let Ok(uevent) = fs::read_to_string(entry.path().join("uevent")) else {
                continue;
            };
            let Some(device) = Device::parse(&uevent) else {
                continue;
            };
            match create(&device, kind) {
                Ok(()) => created += 1,
                Err(e) => log(&format!("creation de /dev/{} : {e}", device.name)),
            }
        }
    }
    for (target, link) in [
        ("/proc/self/fd", "/dev/fd"),
        ("/proc/self/fd/0", "/dev/stdin"),
        ("/proc/self/fd/1", "/dev/stdout"),
        ("/proc/self/fd/2", "/dev/stderr"),
    ] {
        let _ = symlink(target, link);
    }
    umask(previous_mask);
    created
}

/// Crée aussi les périphériques tardifs : le tactile du Wiko n'apparaît qu'une seconde
/// environ après le lancement de l'init.
pub fn watch() {
    let spawned = thread::Builder::new()
        .name("peripheriques".into())
        .spawn(|| {
            let mut known = BTreeSet::new();
            loop {
                let inputs: BTreeSet<_> = fs::read_dir("/sys/class/input")
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.file_name())
                    .collect();
                if inputs != known {
                    known = inputs;
                    populate();
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    if let Err(e) = spawned {
        log(&format!("surveillance des peripheriques impossible : {e}"));
    }
}

fn create(device: &Device<'_>, kind: SFlag) -> Result<(), Errno> {
    let path = Path::new("/dev").join(device.name);
    if let Some(parent) = path.parent() {
        // Si la création échoue, mknod renverra l'erreur utile.
        let _ = fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(parent);
    }
    let number = makedev(device.major.into(), device.minor.into());
    match mknod(&path, kind, Mode::from_bits_truncate(device.mode), number) {
        Err(Errno::EEXIST) => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::Device;

    #[test]
    fn parses_null_device() {
        let parsed = Device::parse("MAJOR=1\nMINOR=3\nDEVNAME=null\nDEVMODE=0666\n");
        assert_eq!(
            parsed,
            Some(Device {
                name: "null",
                major: 1,
                minor: 3,
                mode: 0o666
            })
        );
    }

    #[test]
    fn mode_defaults_to_root_only_and_subdirectories_are_kept() {
        let parsed = Device::parse("MAJOR=13\nMINOR=64\nDEVNAME=input/event0\n");
        assert_eq!(
            parsed.map(|d| (d.name, d.mode)),
            Some(("input/event0", 0o600))
        );
    }

    #[test]
    fn rejects_incomplete_or_escaping_entries() {
        for bad in [
            "",
            "MAJOR=1\nMINOR=3\n",
            "MINOR=3\nDEVNAME=null\n",
            "MAJOR=x\nMINOR=3\nDEVNAME=null\n",
            "MAJOR=1\nMINOR=3\nDEVNAME=../etc/passwd\n",
            "MAJOR=1\nMINOR=3\nDEVNAME=/etc/passwd\n",
            "MAJOR=1\nMINOR=3\nDEVNAME=\n",
        ] {
            assert_eq!(Device::parse(bad), None, "{bad:?}");
        }
    }
}

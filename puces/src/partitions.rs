//! Retrouve la partition `vendor` d'Android, rangée avec d'autres dans `super`.
//!
//! Les pilotes et les firmwares appartiennent au fabricant : on les lit là où ils sont
//! déjà, en lecture seule, sans jamais les copier.

use std::{
    fs::{self, File},
    io,
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::FileExt,
    },
    path::{Path, PathBuf},
};

use nix::{
    errno::Errno,
    mount::{MsFlags, mount},
    sys::stat::{Mode, SFlag, makedev, mknod},
};

const SECTOR: u64 = 512;
const GEOMETRY_MAGIC: u32 = 0x616c_4467;
const HEADER_MAGIC: u32 = 0x414c_5030;
/// La table commence après deux copies de la géométrie.
const TABLES: u64 = 3 * 4096;
/// Taille maximale acceptée pour la table : celle du Wiko fait 64 Kio.
const TABLE_MAX: u32 = 1 << 20;

const LO_READ_ONLY: u32 = 1;
const LO_AUTOCLEAR: u32 = 4;

mod ioctl {
    nix::ioctl_none_bad!(loop_get_free, 0x4c82);
    nix::ioctl_write_int_bad!(loop_set_fd, 0x4c00);
    nix::ioctl_none_bad!(loop_clear_fd, 0x4c01);
    nix::ioctl_write_ptr_bad!(loop_set_status, 0x4c04, super::LoopInfo);
}

/// `struct loop_info64` du noyau.
#[repr(C)]
#[derive(Debug)]
struct LoopInfo {
    device: u64,
    inode: u64,
    rdevice: u64,
    offset: u64,
    size_limit: u64,
    number: u32,
    encrypt_type: u32,
    encrypt_key_size: u32,
    flags: u32,
    file_name: [u8; 64],
    crypt_name: [u8; 64],
    encrypt_key: [u8; 32],
    init: [u64; 2],
}

/// Ce qui suit `KEY=` dans un fichier `uevent`.
fn field<'a>(uevent: &'a str, key: &str) -> Option<&'a str> {
    let mut lines = uevent.lines().filter_map(|line| line.split_once('='));
    lines.find_map(|(k, v)| (k == key).then_some(v))
}

/// Crée `/dev/<name>` si le noyau connaît ce périphérique : celui du Wiko ne le fait pas.
///
/// # Errors
///
/// Si le noyau ne connaît pas ce périphérique.
pub fn device(name: &str) -> io::Result<PathBuf> {
    let path = Path::new("/dev").join(name);
    if path.exists() {
        return Ok(path);
    }
    for (folder, kind) in [
        ("/sys/dev/char", SFlag::S_IFCHR),
        ("/sys/dev/block", SFlag::S_IFBLK),
    ] {
        for entry in fs::read_dir(folder)?.flatten() {
            let Ok(uevent) = fs::read_to_string(entry.path().join("uevent")) else {
                continue;
            };
            if field(&uevent, "DEVNAME") != Some(name) {
                continue;
            }
            let number = |key| field(&uevent, key).and_then(|value| value.parse().ok());
            if let (Some(major), Some(minor)) = (number("MAJOR"), number("MINOR")) {
                let mode = Mode::S_IRUSR | Mode::S_IWUSR;
                match mknod(&path, kind, mode, makedev(major, minor)) {
                    Ok(()) | Err(Errno::EEXIST) => return Ok(path),
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("le noyau n'a pas de périphérique {name}"),
    ))
}

/// Trouve une partition du téléphone par son nom.
fn partition(name: &str) -> io::Result<PathBuf> {
    for entry in fs::read_dir("/sys/class/block")?.flatten() {
        let Ok(uevent) = fs::read_to_string(entry.path().join("uevent")) else {
            continue;
        };
        if field(&uevent, "PARTNAME") == Some(name)
            && let Some(found) = field(&uevent, "DEVNAME")
        {
            return device(found);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("partition {name} introuvable"),
    ))
}

fn mounted(target: &str) -> bool {
    fs::read_to_string("/proc/mounts").is_ok_and(|mounts| {
        mounts
            .lines()
            .any(|line| line.split(' ').nth(1) == Some(target))
    })
}

/// Monte une partition en lecture seule, sans rejouer son journal : rien n'y est écrit.
fn mount_read_only(device: &Path, target: &str) -> io::Result<()> {
    fs::create_dir_all(target)?;
    let flags = MsFlags::MS_RDONLY | MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOEXEC;
    mount(Some(device), target, Some("ext4"), flags, Some("noload"))?;
    Ok(())
}

/// Monte la partition de ce nom, en lecture seule.
///
/// # Errors
///
/// Si elle n'existe pas, ou si ce n'est pas de l'ext4.
pub fn mount_partition(name: &str, target: &str) -> io::Result<()> {
    if mounted(target) {
        return Ok(());
    }
    mount_read_only(&partition(name)?, target)
}

/// Monte la partition logique `vendor` de `super`, en lecture seule.
///
/// # Errors
///
/// Si `super` manque ou si sa table est illisible.
pub fn mount_vendor(target: &str) -> io::Result<()> {
    if mounted(target) {
        return Ok(());
    }
    let image = File::open(partition("super")?)?;
    let (start, size) = find_logical(&image, "vendor")?;

    let control = File::open(device("loop-control")?)?;
    // SAFETY: le descripteur est ouvert et cette commande n'a pas de paramètre.
    let number = unsafe { ioctl::loop_get_free(control.as_raw_fd()) }?;
    let path = device(&format!("loop{number}"))?;
    let device = File::open(&path)?;
    // SAFETY: les deux descripteurs sont ouverts. Le noyau garde sa propre référence.
    unsafe { ioctl::loop_set_fd(device.as_raw_fd(), image.as_fd().as_raw_fd()) }?;
    let info = LoopInfo {
        device: 0,
        inode: 0,
        rdevice: 0,
        offset: start,
        size_limit: size,
        number: 0,
        encrypt_type: 0,
        encrypt_key_size: 0,
        flags: LO_READ_ONLY | LO_AUTOCLEAR,
        file_name: [0; 64],
        crypt_name: [0; 64],
        encrypt_key: [0; 32],
        init: [0; 2],
    };
    // SAFETY: `info` a la disposition de `struct loop_info64`, que le noyau ne fait que lire.
    let set = unsafe { ioctl::loop_set_status(device.as_raw_fd(), &raw const info) };
    let result = set
        .map_err(io::Error::from)
        .and_then(|_| mount_read_only(&path, target));
    if result.is_err() {
        // SAFETY: le descripteur est ouvert et cette commande n'a pas de paramètre.
        let _ = unsafe { ioctl::loop_clear_fd(device.as_raw_fd()) };
    }
    result
}

/// Place d'une partition logique, en octets : début et taille.
fn find_logical(image: &File, wanted: &str) -> io::Result<(u64, u64)> {
    let broken = || io::Error::other("table de super illisible");
    let mut geometry = [0; 52];
    image.read_exact_at(&mut geometry, 4096)?;
    let maximum = word(&geometry, 40).ok_or_else(broken)?;
    if word(&geometry, 0) != Some(GEOMETRY_MAGIC) || maximum > TABLE_MAX {
        return Err(broken());
    }
    let mut table = vec![0; usize::try_from(maximum).map_err(io::Error::other)?];
    image.read_exact_at(&mut table, TABLES)?;
    search(&table, wanted).ok_or_else(|| {
        io::Error::other(format!(
            "partition {wanted} absente de super, ou en morceaux"
        ))
    })
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn index(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(word(data, at)?).ok()
}

/// Cherche dans la table, au format `liblp` d'Android. Une partition en plusieurs morceaux
/// n'est pas acceptée : celle du Wiko n'en a qu'un.
fn search(table: &[u8], wanted: &str) -> Option<(u64, u64)> {
    if word(table, 0)? != HEADER_MAGIC {
        return None;
    }
    let body = table.get(index(table, 8)?..)?;
    let descriptor = |at| {
        Some((
            index(table, at)?,
            index(table, at + 4)?,
            index(table, at + 8)?,
        ))
    };
    let (partitions, count, size) = descriptor(80)?;
    let (extents, extent_count, extent_size) = descriptor(92)?;
    // Une ligne trop courte ferait lire la suivante.
    if size < 52 || extent_size < 24 {
        return None;
    }
    let row = |start: usize, size: usize, n: usize| {
        let at = start.checked_add(size.checked_mul(n)?)?;
        body.get(at..at.checked_add(size)?)
    };
    let found = (0..count)
        .map_while(|n| row(partitions, size, n))
        .find(|row| {
            let name = row.get(..36).unwrap_or_default();
            name.split(|byte| *byte == 0).next() == Some(wanted.as_bytes())
        })?;
    let (first, pieces) = (index(found, 40)?, index(found, 44)?);
    if pieces != 1 || first >= extent_count {
        return None;
    }
    let extent = row(extents, extent_size, first)?;
    let (sectors, kind, start, source) = (
        long(extent, 0)?,
        word(extent, 8)?,
        long(extent, 12)?,
        word(extent, 20)?,
    );
    // Type 0 : une suite de secteurs. Source 0 : `super` lui-même.
    if kind != 0 || source != 0 || sectors == 0 {
        return None;
    }
    Some((start.checked_mul(SECTOR)?, sectors.checked_mul(SECTOR)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Table avec `system` en deux morceaux puis `vendor` en un seul.
    fn table() -> Vec<u8> {
        let mut table = vec![0; 128];
        let words = |table: &mut Vec<u8>, at: usize, values: &[u32]| {
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            table.splice(at..at + bytes.len(), bytes);
        };
        words(&mut table, 0, &[HEADER_MAGIC]);
        words(&mut table, 8, &[128]);
        words(&mut table, 80, &[0, 2, 52, 104, 3, 24]);
        for (name, first, count) in [("system", 0_u32, 2_u32), ("vendor", 2, 1)] {
            let mut row = name.as_bytes().to_vec();
            row.resize(36, 0);
            row.extend([0, first, count, 0].iter().flat_map(|v| v.to_le_bytes()));
            table.extend(row);
        }
        for (sectors, start) in [(8_u64, 2048_u64), (8, 9000), (100, 5000)] {
            table.extend(sectors.to_le_bytes());
            table.extend([0; 4]);
            table.extend(start.to_le_bytes());
            table.extend([0; 4]);
        }
        table.resize(1000, 0);
        table
    }

    #[test]
    fn finds_a_logical_partition_in_one_piece() {
        let table = table();
        assert_eq!(search(&table, "vendor"), Some((5000 * 512, 100 * 512)));
        assert_eq!(search(&table, "system"), None, "en deux morceaux");
        assert_eq!(search(&table, "vend"), None);
    }

    #[test]
    fn refuses_a_broken_table() {
        let table = table();
        for length in 0..304 {
            assert_eq!(
                search(table.get(..length).unwrap_or_default(), "vendor"),
                None
            );
        }
    }
}

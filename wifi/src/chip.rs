//! Réveille la puce radio du processeur : ce que font `wmt_loader` et `wmt_launcher` sous Android.
//!
//! Le pilote `wmt_drv` allume la puce, puis demande à un programme où se trouve son firmware.
//! Il le lit ensuite lui-même dans `/vendor/firmware`.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::{AsFd, AsRawFd},
        unix::fs::FileExt,
    },
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use nix::{
    errno::Errno,
    kmod::{ModuleInitFlags, finit_module},
    poll::{PollFd, PollFlags, PollTimeout, poll},
};
use puces::partitions::device;

use crate::report::say;

pub const FIRMWARE: &str = "/vendor/firmware";
const MODULES: &str = "/vendor/lib/modules";
/// Réglages de la puce, lus par le pilote à côté du firmware.
const SETTINGS: &[u8] = b"WMT_SOC.cfg";
/// Bus interne `BTIF`, et radio FM par le même bus : le choix de `wmt_launcher`.
const MODE: i32 = 0x23;
/// Essais d'allumage. Android en fait vingt.
const TRIES: u32 = 5;
/// Longueur d'un nom pour le pilote.
const NAME: usize = 256;

/// Les numéros des commandes contiennent la taille d'un pointeur : 4 sur le téléphone.
mod ioctl {
    use nix::{request_code_read, request_code_readwrite, request_code_write};
    nix::ioctl_write_int_bad!(set_chip, request_code_write!(b'w', 1, 4));
    nix::ioctl_write_int_bad!(get_chip, request_code_read!(b'w', 3, 4));
    nix::ioctl_write_int_bad!(start_driver, request_code_read!(b'w', 4, 4));
    nix::ioctl_write_int_bad!(forget_sdio, request_code_read!(b'w', 5, 4));

    nix::ioctl_write_int_bad!(set_mode, request_code_write!(0xa0, 5, 4));
    nix::ioctl_write_int_bad!(power, request_code_write!(0xa0, 7, 4));
    nix::ioctl_write_int_bad!(chip_info, request_code_read!(0xa0, 12, 4));
    nix::ioctl_write_int_bad!(set_closing, request_code_write!(0xa0, 13, 4));
    nix::ioctl_write_int_bad!(set_patch_count, request_code_write!(0xa0, 14, 4));
    nix::ioctl_write_ptr_bad!(set_patch, request_code_write!(0xa0, 15, 4), super::Patch);
    nix::ioctl_write_ptr_bad!(
        set_settings,
        request_code_readwrite!(0xa0, 21, 4),
        [u8; super::NAME]
    );
    nix::ioctl_write_int_bad!(query_chip, request_code_read!(0xa0, 22, 4));
    nix::ioctl_write_int_bad!(tell_chip, request_code_write!(0xa0, 23, 4));
    nix::ioctl_write_ptr_bad!(
        set_rom_patch,
        request_code_write!(0xa0, 31, 4),
        super::Patch
    );
}

/// Un fichier de firmware et sa place dans la mémoire de la puce.
#[repr(C)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Patch {
    /// Rang du fichier, ou partie de la puce à laquelle il est destiné.
    kind: u32,
    address: [u8; 4],
    name: [u8; NAME],
}

impl Patch {
    /// Lit l'en-tête d'un fichier. Le premier octet de l'adresse porte en fait le nombre de
    /// fichiers et le rang de celui-ci.
    fn new(name: &str, header: &[u8; 32], rom: bool) -> Option<(Self, i32)> {
        let [order, a, b, c, _, _, _, part] = *header.last_chunk()?;
        let mut field = [0; NAME];
        // Le dernier octet reste nul.
        field
            .get_mut(..name.len())
            .filter(|_| name.len() < NAME)?
            .copy_from_slice(name.as_bytes());
        let kind = if rom { part } else { order & 0x0f };
        let patch = Self {
            kind: kind.into(),
            address: [0, a, b, c],
            name: field,
        };
        Some((patch, (order >> 4).into()))
    }
}

/// Charge un module du noyau. Un module déjà chargé n'est pas une erreur.
pub fn load(name: &str) -> io::Result<()> {
    let file = File::open(format!("{MODULES}/{name}.ko"))?;
    match finit_module(file.as_fd(), c"", ModuleInitFlags::empty()) {
        Ok(()) | Err(Errno::EEXIST) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn open(name: &str) -> io::Result<File> {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        // Le périphérique peut apparaître un peu après le chargement de son pilote.
        match device(name).and_then(|path| OpenOptions::new().read(true).write(true).open(path)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && Instant::now() < end => {
                thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

/// Met en route le pilote de la puce.
fn start_driver() -> io::Result<()> {
    load("wmt_drv")?;
    let detect = open("wmtdetect")?;
    let fd = detect.as_raw_fd();
    // SAFETY: le descripteur est ouvert, et ces commandes ne prennent que des entiers.
    let chip = unsafe { ioctl::get_chip(fd, 0) }?;
    say(&format!("puce radio {chip:#06x}"));
    // SAFETY: comme ci-dessus.
    unsafe {
        ioctl::set_chip(fd, chip)?;
        // Sans effet sur une puce intégrée au processeur.
        let _ = ioctl::forget_sdio(fd, chip);
        ioctl::start_driver(fd, chip)?;
    }
    Ok(())
}

/// La puce allumée. Son pilote reste ouvert : il peut redemander le firmware.
pub struct Chip {
    /// Réglages d'usine, s'ils ont pu être lus.
    calibration: Option<Vec<u8>>,
}

/// Allume la puce et lui donne son firmware.
pub fn start(calibration: Option<Vec<u8>>) -> io::Result<Chip> {
    // Le noyau cherche le firmware dans ce dossier, sans passer par un programme.
    fs::write("/sys/module/firmware_class/parameters/path", FIRMWARE)?;
    // Le pilote ne supporterait pas d'être mis en route deux fois.
    if device("stpwmt").is_err() {
        start_driver()?;
    }

    let driver = Arc::new(open("stpwmt")?);
    let fd = driver.as_raw_fd();
    let mut settings = [0; NAME];
    for (to, from) in settings.iter_mut().zip(SETTINGS) {
        *to = *from;
    }
    // SAFETY: le descripteur est ouvert. Les entiers sont passés par valeur, et `settings` est
    // un texte terminé par zéro, de 256 octets : le pilote en lit 255.
    unsafe {
        let chip = ioctl::query_chip(fd, 0)?;
        ioctl::tell_chip(fd, chip)?;
        ioctl::set_settings(fd, &raw const settings)?;
        ioctl::set_mode(fd, MODE)?;
        ioctl::set_closing(fd, 0)?;
    }

    // L'allumage attend les réponses de ce thread.
    let server = Arc::clone(&driver);
    thread::Builder::new()
        .name("firmware".into())
        .spawn(move || serve(&server))?;
    for attempt in 1..=TRIES {
        // SAFETY: le descripteur est ouvert et la commande prend un entier.
        match unsafe { ioctl::power(fd, 2) } {
            Ok(_) => return Ok(Chip { calibration }),
            Err(e) => say(&format!("allumage de la puce, essai {attempt} : {e}")),
        }
        // SAFETY: comme ci-dessus.
        let _ = unsafe { ioctl::power(fd, 3) };
        thread::sleep(Duration::from_secs(1));
    }
    Err(io::Error::other("la puce radio ne s'allume pas"))
}

/// Répond aux demandes du pilote, tant que le programme tourne.
fn serve(driver: &File) {
    let mut request = [0; NAME];
    loop {
        let mut wait = [PollFd::new(driver.as_fd(), PollFlags::POLLIN)];
        if let Err(e) = poll(&mut wait, PollTimeout::NONE)
            && e != Errno::EINTR
        {
            say(&format!("attente du pilote : {e}"));
            return;
        }
        let length = match (&*driver).read(&mut request) {
            Ok(length) => length,
            Err(e) => {
                say(&format!("lecture du pilote : {e}"));
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let text = String::from_utf8_lossy(request.get(..length).unwrap_or_default());
        let text = text.trim_end_matches(['\0', '\n']);
        if text.is_empty() {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let answer = match text {
            "srh_patch" => send_patches(driver, "soc1_0_patch_mcu", false),
            "srh_rom_patch" => send_patches(driver, "soc1_0_ram_", true),
            _ => Err(io::Error::other("demande inconnue")),
        };
        say(&format!("le pilote demande « {text} » : {answer:?}"));
        let answer = if answer.is_ok() { "ok" } else { "fail" };
        if let Err(e) = (&*driver).write_all(answer.as_bytes()) {
            say(&format!("réponse au pilote : {e}"));
        }
    }
}

/// Donne au pilote le nom et la place des fichiers qui commencent par `prefix`.
fn send_patches(driver: &File, prefix: &str, rom: bool) -> io::Result<usize> {
    let fd = driver.as_raw_fd();
    let patches = find_patches(Path::new(FIRMWARE), prefix, rom)?;
    if patches.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    if !rom {
        // SAFETY: le descripteur est ouvert et la commande prend un entier.
        let version = unsafe { ioctl::chip_info(fd, 2) };
        say(&format!("version de la puce : {version:x?}"));
    }
    for (position, (patch, count)) in patches.iter().enumerate() {
        // SAFETY: le descripteur est ouvert. `patch` a la disposition attendue par le
        // pilote, qui ne fait que le lire, et son nom se termine par zéro.
        unsafe {
            if rom {
                ioctl::set_rom_patch(fd, &raw const *patch)?;
            } else {
                if position == 0 {
                    // Refusé si le nombre est déjà connu, après un premier essai.
                    let _ = ioctl::set_patch_count(fd, *count);
                }
                ioctl::set_patch(fd, &raw const *patch)?;
            }
        }
    }
    Ok(patches.len())
}

fn find_patches(folder: &Path, prefix: &str, rom: bool) -> io::Result<Vec<(Patch, i32)>> {
    let mut names: Vec<String> = fs::read_dir(folder)?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(prefix) && name.ends_with("_hdr.bin"))
        .collect();
    names.sort();
    let read = |name: String| {
        let mut header = [0; 32];
        File::open(folder.join(&name))?.read_exact_at(&mut header, 0)?;
        Patch::new(&name, &header, rom).ok_or_else(|| io::Error::other("nom trop long"))
    };
    names.into_iter().map(read).collect()
}

impl Chip {
    /// Donne au pilote les réglages d'usine de la radio, puis demande une interface réseau.
    pub fn enable(&self) -> io::Result<()> {
        load("wmt_chrdev_wifi")?;
        load("wlan_drv_gen4m")?;
        let mut switch = open("wmtWifi")?;
        if let Some(data) = &self.calibration {
            // Le pilote attend tout en une seule écriture.
            let message = [b"WR-BUF:NVRAM", data.as_slice()].concat();
            match switch.write_all(&message) {
                Ok(()) => say("réglages d'usine transmis"),
                Err(e) => say(&format!("réglages d'usine refusés : {e}")),
            }
        }
        say("allumage du Wi-Fi");
        switch.write_all(b"1")
    }
}

/// Éteint la partie Wi-Fi de la puce.
pub fn disable() -> io::Result<()> {
    open("wmtWifi")?.write_all(b"0")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// En-tête avec la même forme que ceux du Wiko.
    fn header(address: [u8; 4], part: u8) -> [u8; 32] {
        let mut header = [b'x'; 32];
        for (to, from) in header
            .iter_mut()
            .skip(24)
            .zip(address.into_iter().chain([0, 0, 0, part]))
        {
            *to = from;
        }
        header
    }

    #[test]
    fn reads_where_the_firmware_goes() -> Result<(), &'static str> {
        let header = header([0x11, 0, 0x14, 0xf0], 3);
        let (patch, _) = Patch::new("ram_wifi", &header, true).ok_or("refusé")?;
        assert_eq!((patch.kind, patch.address), (3, [0, 0, 0x14, 0xf0]));
        assert!(patch.name.starts_with(b"ram_wifi\0"));
        let (patch, count) = Patch::new("patch", &header, false).ok_or("refusé")?;
        assert_eq!((patch.kind, count), (1, 1));
        assert!(Patch::new(&"x".repeat(NAME), &header, true).is_none());
        Ok(())
    }

    #[test]
    fn layout_matches_the_driver() {
        assert_eq!(size_of::<Patch>(), 264);
    }
}

//! Port série par USB : vu du PC, le téléphone devient un port COM.
//!
//! Le noyau construit le périphérique à partir d'une arborescence `configfs`.
//! La fonction ACM est standard : Windows 10 et suivants n'ont pas besoin de pilote.

use std::{
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use nix::mount::MsFlags;

use crate::{devices, log::log, mounts};

const CONFIGFS: &str = "/sys/kernel/config";
const GADGET: &str = "/sys/kernel/config/usb_gadget/rustine";

/// Terminal créé par le noyau pour la première fonction ACM.
pub const TTY: &str = "ttyGS0";

/// Crée le port série USB s'il ne l'est pas déjà.
///
/// # Errors
///
/// Échoue notamment tant que le contrôleur USB n'est pas prêt. L'appel peut être
/// répété sans risque : chaque étape déjà faite est conservée.
pub fn setup() -> io::Result<()> {
    let gadget = Path::new(GADGET);
    if !Path::new(CONFIGFS).join("usb_gadget").is_dir() {
        let flags = MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOEXEC;
        mounts::try_mount("configfs", CONFIGFS, flags, None);
    }
    describe(gadget)?;
    if !Path::new("/dev").join(TTY).exists() {
        devices::populate();
    }

    let bound = fs::read_to_string(gadget.join("UDC"))?;
    if bound.trim().is_empty() {
        let controller = first_controller()?;
        fs::write(gadget.join("UDC"), &controller)?;
        log(&format!("port serie USB actif sur {controller}"));
    }
    Ok(())
}

/// Écrit l'identité et la composition du périphérique USB.
fn describe(gadget: &Path) -> io::Result<()> {
    let strings = gadget.join("strings/0x409");
    let config = gadget.join("configs/c.1");
    let function = gadget.join("functions/acm.usb0");
    let link = config.join("acm.usb0");
    if link.exists() {
        return Ok(());
    }
    for dir in [&strings, &config, &function] {
        fs::create_dir_all(dir)?;
    }
    let attributes: [(PathBuf, &str); 9] = [
        // Identifiants « Multifunction Composite Gadget » de la Linux Foundation.
        (gadget.join("idVendor"), "0x1d6b"),
        (gadget.join("idProduct"), "0x0104"),
        // Classe « composite avec IAD » : Windows associe alors usbser.sys tout seul.
        (gadget.join("bDeviceClass"), "0xef"),
        (gadget.join("bDeviceSubClass"), "0x02"),
        (gadget.join("bDeviceProtocol"), "0x01"),
        (strings.join("manufacturer"), "Rustine"),
        (strings.join("product"), "Rustine console"),
        (strings.join("serialnumber"), "rustine-0"),
        (config.join("MaxPower"), "500"),
    ];
    for (path, value) in attributes {
        fs::write(&path, value)
            .map_err(|e| io::Error::new(e.kind(), format!("{} : {e}", path.display())))?;
    }
    symlink(function, link)
}

/// Nom du premier contrôleur USB capable de jouer le rôle de périphérique.
fn first_controller() -> io::Result<String> {
    let not_found = || io::Error::new(io::ErrorKind::NotFound, "aucun controleur USB");
    let entry = fs::read_dir("/sys/class/udc")?
        .next()
        .ok_or_else(not_found)??;
    entry.file_name().into_string().map_err(|_| not_found())
}

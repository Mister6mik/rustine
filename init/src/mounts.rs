//! Montage des systèmes de fichiers virtuels.

use std::fs;

use nix::{
    errno::Errno,
    mount::{MsFlags, mount},
};

use crate::{devices, log::log};

/// Option de la ligne de commande du noyau qui force la création manuelle de `/dev`.
const NO_DEVTMPFS: &str = "rustine.nodevtmpfs";

/// Prépare `/proc`, `/sys`, `/dev`, `/dev/pts`, `/run` et `/tmp`.
pub fn setup() {
    let hardened = MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOEXEC;
    try_mount("proc", "/proc", hardened, None);
    try_mount("sysfs", "/sys", hardened, None);

    let forced = fs::read_to_string("/proc/cmdline").is_ok_and(|c| has_option(&c, NO_DEVTMPFS));
    if forced || !try_mount("devtmpfs", "/dev", MsFlags::MS_NOSUID, Some("mode=0755")) {
        // Beaucoup de noyaux Android sont compilés sans devtmpfs.
        if try_mount("tmpfs", "/dev", MsFlags::MS_NOSUID, Some("mode=0755")) {
            let created = devices::populate();
            log(&format!(
                "pas de devtmpfs, {created} peripheriques crees depuis /sys"
            ));
        }
    }

    let no_exec = MsFlags::MS_NOSUID | MsFlags::MS_NOEXEC;
    try_mount(
        "devpts",
        "/dev/pts",
        no_exec,
        Some("mode=0620,ptmxmode=0666"),
    );
    let tmp = MsFlags::MS_NOSUID | MsFlags::MS_NODEV;
    try_mount("tmpfs", "/run", tmp, Some("mode=0755"));
    try_mount("tmpfs", "/tmp", tmp, Some("mode=1777"));
}

/// Monte `fs_type` sur `dir`. Renvoie `true` si c'est monté au retour.
pub fn try_mount(fs_type: &str, dir: &str, flags: MsFlags, data: Option<&str>) -> bool {
    if let Err(e) = fs::create_dir_all(dir) {
        log(&format!("creation de {dir} : {e}"));
    }
    match mount(Some(fs_type), dir, Some(fs_type), flags, data) {
        // EBUSY : le noyau l'a déjà monté (CONFIG_DEVTMPFS_MOUNT).
        Ok(()) | Err(Errno::EBUSY) => true,
        Err(e) => {
            log(&format!("montage {fs_type} sur {dir} : {e}"));
            false
        }
    }
}

/// Cherche une option exacte dans la ligne de commande du noyau.
fn has_option(cmdline: &str, option: &str) -> bool {
    cmdline.split_ascii_whitespace().any(|word| word == option)
}

#[cfg(test)]
mod tests {
    use super::has_option;

    #[test]
    fn option_matches_whole_words_only() {
        assert!(has_option("console=ttyS0 rustine.x\n", "rustine.x"));
        assert!(!has_option("rustine.xy", "rustine.x"));
        assert!(!has_option("", "rustine.x"));
    }
}

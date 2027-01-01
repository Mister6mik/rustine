//! Met en route le Wi-Fi du téléphone et cherche les réseaux.
//!
//! `wifi` allume la radio si besoin, puis affiche les réseaux. `wifi non` l'éteint.
//! Rien ne se lance tout seul au démarrage : un pilote qui plante ne peut donc pas empêcher
//! Rustine de démarrer.

mod chip;
mod netlink;
mod partitions;
mod report;
mod scan;

use std::{env, fs, io, path::Path, process::ExitCode, thread, time::Duration};

use nix::unistd::Uid;

use report::say;
use scan::{INTERFACE, Security};

/// Réglages d'usine de la radio, propres à chaque téléphone.
const FACTORY: &str = "/run/nvdata";
const CALIBRATION: &str = "/run/nvdata/APCFG/APRDEB/WIFI";

fn main() -> ExitCode {
    if !Uid::effective().is_root() {
        say("il faut être root");
        return ExitCode::FAILURE;
    }
    let result = match env::args().nth(1).as_deref() {
        None => search(),
        Some("non") => chip::disable().inspect(|()| say("Wi-Fi éteint")),
        Some(_) => {
            say("usage : wifi, ou wifi non");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            say(&format!("ÉCHEC : {e}"));
            say("derniers messages du noyau (tout est dans /data/wifi-noyau.txt) :");
            for line in report::kernel_messages(40) {
                say(&line);
            }
            ExitCode::FAILURE
        }
    }
}

fn exists() -> bool {
    Path::new("/sys/class/net").join(INTERFACE).exists()
}

fn search() -> io::Result<()> {
    if !exists() {
        report::restart();
        start()?;
    }
    scan::bring_up()?;
    say("recherche des réseaux");
    let networks = scan::scan()?;
    for network in &networks {
        let security = match network.security {
            Security::Open => "ouvert",
            Security::Old => "WEP ou WPA",
            Security::Wpa2 => "WPA2",
            Security::Wpa3 => "WPA3",
            Security::Enterprise => "entreprise",
        };
        say(&format!(
            "{:4} dBm  {} MHz  {security:10}  {}",
            network.signal, network.frequency, network.name
        ));
    }
    say(&format!("{} réseau(x)", networks.len()));
    Ok(())
}

/// Un message avant chaque étape : si le téléphone redémarre, on saura laquelle est en cause.
fn start() -> io::Result<()> {
    say("lecture de la partition vendor");
    partitions::mount_vendor("/vendor")?;
    say("allumage de la puce radio");
    chip::start()?;
    let calibration = partitions::mount_partition("nvdata", FACTORY)
        .and_then(|()| fs::read(CALIBRATION))
        .inspect_err(|e| say(&format!("pas de réglages d'usine : {e}")));
    say("chargement du pilote Wi-Fi");
    chip::enable(calibration.ok().as_deref())?;
    for _ in 0..100 {
        if exists() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(io::Error::other("le pilote n'a pas créé wlan0"))
}

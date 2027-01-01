//! Signe de vie : le téléphone vibre et l'écran clignote au démarrage.
//!
//! Le Wiko n'a pas de console série accessible. Si l'USB ne marche pas, c'est le
//! seul moyen de distinguer « le noyau n'a pas démarré » de « l'USB est en panne ».
//! Tout est facultatif : un périphérique absent est simplement ignoré.

use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use crate::log::log;

const PULSES: usize = 3;
const PULSE: Duration = Duration::from_millis(250);

/// Lance le signe de vie sans retarder le démarrage.
pub fn announce() {
    let spawned = thread::Builder::new()
        .name("signe-de-vie".into())
        .spawn(|| run(Path::new("/sys/class"), PULSE));
    if let Err(e) = spawned {
        log(&format!("signe de vie impossible : {e}"));
    }
}

fn run(class: &Path, pulse: Duration) {
    let vibrator = class.join("leds/vibrator");
    let screens = backlights(class);
    log(&format!(
        "signe de vie : vibreur {}, {} retroeclairage(s)",
        if vibrator.exists() {
            "trouve"
        } else {
            "absent"
        },
        screens.len()
    ));
    for _ in 0..PULSES {
        // Les erreurs sont ignorées : il n'y a rien de mieux à faire que continuer.
        let _ = vibrate(&vibrator, pulse);
        let previous: Vec<_> = screens
            .iter()
            .map(|screen| fs::read_to_string(screen).ok())
            .collect();
        for screen in &screens {
            let _ = fs::write(screen, "0");
        }
        thread::sleep(pulse);
        for (screen, level) in screens.iter().zip(previous) {
            // Un écran déjà éteint est allumé, pour que le clignotement se voie.
            let level = level.unwrap_or_default();
            let level = match level.trim() {
                "" | "0" => "128",
                level => level,
            };
            let _ = fs::write(screen, level);
        }
        thread::sleep(pulse);
    }
}

/// Interface « transient » des LED, celle qu'utilise aussi Android pour le vibreur.
fn vibrate(vibrator: &Path, duration: Duration) -> io::Result<()> {
    fs::write(vibrator.join("state"), "1")?;
    fs::write(vibrator.join("duration"), duration.as_millis().to_string())?;
    fs::write(vibrator.join("activate"), "1")
}

/// Fichiers de luminosité de tous les rétroéclairages.
pub fn backlights(class: &Path) -> Vec<PathBuf> {
    let list = |dir: &str| {
        fs::read_dir(class.join(dir))
            .into_iter()
            .flatten()
            .flatten()
    };
    let leds = list("leds").filter(|e| e.file_name().to_string_lossy().contains("backlight"));
    list("backlight")
        .chain(leds)
        .map(|entry| entry.path().join("brightness"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process, time::Duration};

    use super::run;

    #[test]
    fn pulses_then_restores_brightness() -> std::io::Result<()> {
        let class = env::temp_dir().join(format!("rustine-alive-{}", process::id()));
        let screen = class.join("leds/lcd-backlight");
        let dark = class.join("backlight/panel");
        let vibrator = class.join("leds/vibrator");
        for dir in [&screen, &dark, &vibrator] {
            fs::create_dir_all(dir)?;
        }
        fs::write(screen.join("brightness"), "102\n")?;
        fs::write(dark.join("brightness"), "0\n")?;

        run(&class, Duration::from_millis(1));

        assert_eq!(fs::read_to_string(screen.join("brightness"))?, "102");
        assert_eq!(fs::read_to_string(dark.join("brightness"))?, "128");
        assert_eq!(fs::read_to_string(vibrator.join("duration"))?, "1");
        assert_eq!(fs::read_to_string(vibrator.join("activate"))?, "1");
        fs::remove_dir_all(class)
    }

    #[test]
    fn missing_devices_are_ignored() {
        run(std::path::Path::new("/nonexistent"), Duration::ZERO);
    }
}

//! Batterie : suit la charge et éteint le téléphone avant la décharge complète.

use std::{fs, path::Path, thread, time::Duration};

use crate::{
    log::log,
    power::{Action, request},
};

const PERIOD: Duration = Duration::from_secs(10);
/// Tension d'arrêt, en microvolts. Plus bas, une batterie au lithium s'abîme.
///
/// On se fie à la tension plutôt qu'au pourcentage : sur les puces `MediaTek`, son
/// calcul peut compter sur un programme d'Android, absent ici.
const EMPTY: u32 = 3_400_000;
/// En dehors, la mesure est fausse ou dans une autre unité : on l'ignore.
const PLAUSIBLE: std::ops::RangeInclusive<u32> = 2_500_000..=5_000_000;
/// Mesures basses d'affilée avant l'arrêt : un pic de consommation ne suffit pas.
const LOW_READINGS: u32 = 3;

/// État de la batterie à un instant donné.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Reading {
    percent: u32,
    charging: bool,
    microvolts: Option<u32>,
}

impl Reading {
    /// Lit le fichier `uevent` d'une alimentation. `None` si ce n'est pas une batterie.
    fn parse(uevent: &str) -> Option<Self> {
        let field = |key: &str| {
            uevent
                .lines()
                .filter_map(|line| line.strip_prefix("POWER_SUPPLY_")?.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        };
        Some(Self {
            percent: field("CAPACITY")?.parse().ok()?,
            charging: matches!(field("STATUS")?, "Charging" | "Full"),
            microvolts: field("VOLTAGE_NOW")
                .and_then(|v| v.parse().ok())
                .filter(|v| PLAUSIBLE.contains(v)),
        })
    }

    fn is_low(&self) -> bool {
        !self.charging && self.microvolts.is_some_and(|v| v <= EMPTY)
    }

    fn describe(&self) -> String {
        let state = if self.charging {
            "en charge"
        } else {
            "sur batterie"
        };
        let volts = self.microvolts.map_or_else(String::new, |v| {
            format!(", {},{:02} V", v / 1_000_000, v / 10_000 % 100)
        });
        format!("batterie : {} %, {state}{volts}", self.percent)
    }
}

/// Surveille la batterie dans un thread à part.
pub fn start() {
    let spawned = thread::Builder::new().name("batterie".into()).spawn(run);
    if let Err(e) = spawned {
        log(&format!("suivi de la batterie impossible : {e}"));
    }
}

fn run() {
    let mut reported: Option<Reading> = None;
    let mut low = 0;
    loop {
        if let Some(reading) = read(Path::new("/sys/class/power_supply")) {
            // Une ligne par tranche de 10 % ou par branchement : le journal reste lisible.
            let news = reported.as_ref().is_none_or(|old| {
                old.charging != reading.charging || old.percent / 10 != reading.percent / 10
            });
            low = if reading.is_low() { low + 1 } else { 0 };
            if news || low == 1 {
                log(&reading.describe());
                reported = Some(reading);
            }
            if low == LOW_READINGS {
                log("batterie vide, arret");
                request(Action::PowerOff);
            }
        }
        thread::sleep(PERIOD);
    }
}

/// Première batterie trouvée parmi les alimentations.
fn read(supplies: &Path) -> Option<Reading> {
    fs::read_dir(supplies).ok()?.flatten().find_map(|supply| {
        let uevent = fs::read_to_string(supply.path().join("uevent")).ok()?;
        Reading::parse(&uevent)
    })
}

#[cfg(test)]
mod tests {
    use super::Reading;

    #[test]
    fn reads_the_wiko_battery() {
        let reading = Reading::parse(
            "POWER_SUPPLY_NAME=battery\nPOWER_SUPPLY_STATUS=Charging\n\
             POWER_SUPPLY_CAPACITY=63\nPOWER_SUPPLY_VOLTAGE_NOW=3871000\n\
             POWER_SUPPLY_CAPACITY_LEVEL=Normal\n",
        );
        let text = reading.map(|r| r.describe());
        assert_eq!(text.as_deref(), Some("batterie : 63 %, en charge, 3,87 V"));
    }

    #[test]
    fn ignores_chargers() {
        for other in ["", "POWER_SUPPLY_NAME=usb\nPOWER_SUPPLY_ONLINE=1\n"] {
            assert_eq!(Reading::parse(other), None);
        }
    }

    #[test]
    fn is_low_only_when_discharging_with_a_credible_voltage() {
        for (status, volts, low) in [
            ("Discharging", "3350000", true),
            ("Not charging", "3350000", true),
            ("Charging", "3350000", false),
            ("Discharging", "3871000", false),
            ("Discharging", "3300", false),
            ("Discharging", "0", false),
            ("Discharging", "-1", false),
        ] {
            let uevent = format!(
                "POWER_SUPPLY_STATUS={status}\nPOWER_SUPPLY_CAPACITY=5\n\
                 POWER_SUPPLY_VOLTAGE_NOW={volts}\n"
            );
            let reading = Reading::parse(&uevent);
            assert_eq!(reading.map(|r| r.is_low()), Some(low), "{status} {volts}");
        }
    }
}

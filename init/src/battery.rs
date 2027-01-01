//! Batterie : suit la charge et éteint le téléphone avant la décharge complète.

use std::{path::Path, thread, time::Duration};

use commun::{Reading, battery};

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
/// Mesures basses d'affilée avant l'arrêt : un pic de consommation ne suffit pas.
const LOW_READINGS: u32 = 3;

fn is_low(reading: &Reading) -> bool {
    !reading.charging && reading.microvolts.is_some_and(|v| v <= EMPTY)
}

fn describe(reading: &Reading) -> String {
    let state = if reading.charging {
        "en charge"
    } else {
        "sur batterie"
    };
    let volts = reading.microvolts.map_or_else(String::new, |v| {
        format!(", {},{:02} V", v / 1_000_000, v / 10_000 % 100)
    });
    format!("batterie : {}, {state}{volts}", reading.label())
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
        if let Some(reading) = battery(Path::new("/sys/class/power_supply")) {
            // Une ligne tous les 10 % ou par branchement : le journal reste lisible.
            let news = reported.as_ref().is_none_or(|old| {
                old.charging != reading.charging || old.percent.abs_diff(reading.percent) >= 10
            });
            low = if is_low(&reading) { low + 1 } else { 0 };
            if news || low == 1 {
                log(&describe(&reading));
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

#[cfg(test)]
mod tests {
    use super::{Reading, describe, is_low};

    #[test]
    fn describes_the_reading_for_the_journal() {
        let reading = Reading {
            percent: 63,
            estimated: false,
            charging: true,
            microvolts: Some(3_871_000),
        };
        assert_eq!(describe(&reading), "batterie : 63 %, en charge, 3,87 V");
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
                "POWER_SUPPLY_STATUS={status}\nPOWER_SUPPLY_CAPACITY=-1\n\
                 POWER_SUPPLY_VOLTAGE_NOW={volts}\n"
            );
            let reading = Reading::parse(&uevent);
            assert_eq!(reading.is_some_and(|r| is_low(&r)), low, "{status} {volts}");
        }
    }
}

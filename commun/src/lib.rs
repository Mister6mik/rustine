//! Lecture de la batterie et du rétroéclairage dans `/sys`, et ce que se disent les programmes
//! du système : Wi-Fi, réseau mobile, messages et carnet.

pub mod contacts;
pub mod messages;
pub mod modem;
pub mod sms;
pub mod wifi;

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Jours depuis 1970 d'une date, d'après l'algorithme de Howard Hinnant.
#[must_use]
pub fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let in_era = year.rem_euclid(400);
    let in_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + in_era * 365 + in_era / 4 - in_era / 100 + in_year - 719_468
}

/// En dehors, la mesure est fausse ou dans une autre unité : on l'ignore.
const PLAUSIBLE: std::ops::RangeInclusive<u32> = 2_500_000..=5_000_000;

/// Charge d'une batterie au lithium selon sa tension au repos : (millivolts, pour cent).
const CURVE: [(u32, u32); 11] = [
    (3450, 0),
    (3650, 10),
    (3720, 20),
    (3770, 30),
    (3800, 40),
    (3840, 50),
    (3900, 60),
    (3980, 70),
    (4070, 80),
    (4160, 90),
    (4300, 100),
];

/// État de la batterie à un instant donné.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Charge, en pour cent.
    pub percent: u32,
    /// Vrai si la charge est déduite de la tension, donc approximative.
    pub estimated: bool,
    /// Vrai si le téléphone est branché et se charge, ou est plein.
    pub charging: bool,
    /// Tension, si elle est crédible.
    pub microvolts: Option<u32>,
}

impl Reading {
    /// Lit le fichier `uevent` d'une alimentation. `None` si ce n'est pas une batterie.
    #[must_use]
    pub fn parse(uevent: &str) -> Option<Self> {
        let field = |key: &str| {
            uevent
                .lines()
                .filter_map(|line| line.strip_prefix("POWER_SUPPLY_")?.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        };
        let charging = matches!(field("STATUS")?, "Charging" | "Full");
        let microvolts = field("VOLTAGE_NOW")
            .and_then(|v| v.parse().ok())
            .filter(|v| PLAUSIBLE.contains(v));
        // Le noyau du Wiko répond -1 quand il démarre depuis `boot` : il attend le calcul
        // d'un programme d'Android.
        let known = field("CAPACITY")?.parse().ok().filter(|p| *p <= 100);
        Some(Self {
            percent: known.or_else(|| microvolts.map(estimate))?,
            estimated: known.is_none(),
            charging,
            microvolts,
        })
    }

    /// Charge à afficher, par exemple « 63 % », ou « ~60 % » si elle est approximative.
    #[must_use]
    pub fn label(&self) -> String {
        let about = if self.estimated { "~" } else { "" };
        format!("{about}{} %", self.percent)
    }

    /// Garde l'ancienne estimation si elle a peu bougé : la tension varie sans cesse.
    #[must_use]
    pub fn steadied(mut self, previous: Option<&Self>) -> Self {
        if let Some(old) = previous
            && self.estimated
            && old.estimated
            && old.percent.abs_diff(self.percent) <= 5
        {
            self.percent = old.percent;
        }
        self
    }
}

/// Charge d'après la tension, à 5 % près.
fn estimate(microvolts: u32) -> u32 {
    let level = microvolts / 1000;
    let mut percent = 0;
    for ((low, from), (high, to)) in CURVE.iter().zip(CURVE.iter().skip(1)) {
        if level >= *low {
            percent = from + (to - from) * (level.min(*high) - low) / (high - low);
        }
    }
    (percent + 2) / 5 * 5
}

/// Première batterie trouvée parmi les alimentations.
#[must_use]
pub fn battery(supplies: &Path) -> Option<Reading> {
    fs::read_dir(supplies).ok()?.flatten().find_map(|supply| {
        let uevent = fs::read_to_string(supply.path().join("uevent")).ok()?;
        Reading::parse(&uevent)
    })
}

/// Fichiers de luminosité de tous les rétroéclairages.
#[must_use]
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
    use super::Reading;

    #[test]
    fn reads_the_wiko_battery() {
        let reading = Reading::parse(
            "POWER_SUPPLY_NAME=battery\nPOWER_SUPPLY_STATUS=Charging\n\
             POWER_SUPPLY_CAPACITY=63\nPOWER_SUPPLY_VOLTAGE_NOW=3871000\n\
             POWER_SUPPLY_CAPACITY_LEVEL=Normal\n",
        );
        let expected = Reading {
            percent: 63,
            estimated: false,
            charging: true,
            microvolts: Some(3_871_000),
        };
        assert_eq!(reading, Some(expected));
    }

    #[test]
    fn estimates_the_charge_when_the_kernel_does_not_know_it() {
        let read = |capacity: &str, volts: u32| {
            Reading::parse(&format!(
                "POWER_SUPPLY_STATUS=Discharging\nPOWER_SUPPLY_CAPACITY={capacity}\n\
                 POWER_SUPPLY_VOLTAGE_NOW={volts}\n"
            ))
        };
        for (volts, percent) in [
            (3_300_000, 0),
            (3_650_000, 10),
            (3_871_000, 55),
            (4_300_000, 100),
            (4_450_000, 100),
        ] {
            let reading = read("-1", volts);
            assert_eq!(
                reading.map(|r| (r.percent, r.estimated)),
                Some((percent, true))
            );
        }
        assert_eq!(read("-1", 0), None, "ni charge ni tension");
        let old = read("-1", 3_871_000);
        let steady = |volts| Some(read("-1", volts)?.steadied(old.as_ref()).label());
        assert_eq!(steady(3_900_000).as_deref(), Some("~55 %"));
        assert_eq!(steady(3_980_000).as_deref(), Some("~70 %"));
        assert_eq!(
            read("42", 3_980_000).map(|r| r.label()).as_deref(),
            Some("42 %")
        );
    }

    #[test]
    fn ignores_chargers() {
        for other in ["", "POWER_SUPPLY_NAME=usb\nPOWER_SUPPLY_ONLINE=1\n"] {
            assert_eq!(Reading::parse(other), None);
        }
    }
}

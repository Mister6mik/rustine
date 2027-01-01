//! Lecture de la batterie et du rétroéclairage dans `/sys`.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// En dehors, la mesure est fausse ou dans une autre unité : on l'ignore.
const PLAUSIBLE: std::ops::RangeInclusive<u32> = 2_500_000..=5_000_000;

/// État de la batterie à un instant donné.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Charge, en pour cent.
    pub percent: u32,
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
        Some(Self {
            percent: field("CAPACITY")?.parse().ok()?,
            charging: matches!(field("STATUS")?, "Charging" | "Full"),
            microvolts: field("VOLTAGE_NOW")
                .and_then(|v| v.parse().ok())
                .filter(|v| PLAUSIBLE.contains(v)),
        })
    }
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
            charging: true,
            microvolts: Some(3_871_000),
        };
        assert_eq!(reading, Some(expected));
    }

    #[test]
    fn ignores_chargers() {
        for other in ["", "POWER_SUPPLY_NAME=usb\nPOWER_SUPPLY_ONLINE=1\n"] {
            assert_eq!(Reading::parse(other), None);
        }
    }
}

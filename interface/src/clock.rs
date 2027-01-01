//! Date et heure de Paris.
//!
//! L'horloge du téléphone est en heure universelle. La France ajoute une heure, ou deux
//! entre le dernier dimanche de mars et le dernier dimanche d'octobre, à 1 h UTC.

use std::time::{SystemTime, UNIX_EPOCH};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const WEEKDAYS: [&str; 7] = [
    "Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi", "Dimanche",
];
const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

/// Un instant, à la minute près.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    hour: i64,
    minute: i64,
    /// 0 pour lundi.
    weekday: i64,
    day: i64,
    month: i64,
}

impl Clock {
    pub fn now() -> Self {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self::at(i64::try_from(elapsed.as_secs()).unwrap_or(0))
    }

    /// Heure de Paris, `seconds` après le 1er janvier 1970 en temps universel.
    pub fn at(seconds: i64) -> Self {
        let (year, ..) = date(seconds.div_euclid(DAY));
        let summer = last_sunday(year, 3) * DAY + HOUR..last_sunday(year, 10) * DAY + HOUR;
        let offset = if summer.contains(&seconds) { 2 } else { 1 };
        let local = seconds.saturating_add(offset * HOUR);
        let days = local.div_euclid(DAY);
        let (_, month, day) = date(days);
        Self {
            hour: local.rem_euclid(DAY) / HOUR,
            minute: local.rem_euclid(HOUR) / 60,
            weekday: weekday(days),
            day,
            month,
        }
    }

    /// Par exemple « 16:10 ».
    pub fn time(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// Par exemple « Vendredi 1er janvier ».
    pub fn date(&self) -> String {
        let name = |names: &[&'static str], index: i64| {
            let index = usize::try_from(index).unwrap_or(usize::MAX);
            names.get(index).copied().unwrap_or_default()
        };
        format!(
            "{} {}{} {}",
            name(&WEEKDAYS, self.weekday),
            self.day,
            if self.day == 1 { "er" } else { "" },
            name(&MONTHS, self.month - 1)
        )
    }
}

/// Jour de la semaine, 0 pour lundi. Le 1er janvier 1970 était un jeudi.
fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

/// Année, mois et jour, `days` jours après le 1er janvier 1970.
///
/// Algorithme `civil_from_days` de Howard Hinnant : les années y commencent en mars, pour
/// que le 29 février soit le dernier jour.
fn date(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Dernier dimanche d'un mois de 31 jours, en jours depuis le 1er janvier 1970.
fn last_sunday(year: i64, month: i64) -> i64 {
    // Algorithme inverse, `days_from_civil`.
    let (year, shifted) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * shifted + 2) / 5 + 30;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = year.div_euclid(400) * 146_097 + day_of_era - 719_468;
    days - (weekday(days) + 1) % 7
}

#[cfg(test)]
mod tests {
    use super::Clock;

    fn text(seconds: i64) -> String {
        let clock = Clock::at(seconds);
        format!("{} {}", clock.date(), clock.time())
    }

    #[test]
    fn adds_one_hour_in_winter_and_two_in_summer() {
        // Valeurs de `TZ=Europe/Paris date -d @…`.
        for (seconds, expected) in [
            (1_798_830_779, "Vendredi 1er janvier 20:12"),
            (1_806_195_599, "Dimanche 28 mars 01:59"),
            (1_806_195_600, "Dimanche 28 mars 03:00"),
            (1_824_944_399, "Dimanche 31 octobre 02:59"),
            (1_824_944_400, "Dimanche 31 octobre 02:00"),
            (1_830_293_940, "Vendredi 31 décembre 23:59"),
            (1_835_395_200, "Mardi 29 février 01:00"),
            (0, "Jeudi 1er janvier 01:00"),
        ] {
            assert_eq!(text(seconds), expected, "{seconds}");
        }
    }
}

//! Date et heure de Paris.
//!
//! L'horloge du téléphone est en heure universelle. La France ajoute une heure, ou deux
//! entre le dernier dimanche de mars et le dernier dimanche d'octobre, à 1 h UTC.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    summer: bool,
    hour: i64,
    minute: i64,
    /// 0 pour lundi.
    weekday: i64,
    day: i64,
    month: i64,
}

/// L'heure qu'il est, en secondes depuis 1970.
#[must_use]
pub fn seconds() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    i64::try_from(elapsed.unwrap_or_default().as_secs()).unwrap_or(0)
}

impl Clock {
    /// L'heure qu'il est.
    #[must_use]
    pub fn now() -> Self {
        Self::at(seconds())
    }

    /// Temps qui reste avant la minute suivante.
    #[must_use]
    pub fn until_next_minute() -> Duration {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Duration::from_secs(60 - elapsed.as_secs() % 60)
    }

    /// Jour et heure vus depuis maintenant, par exemple « Hier, 22:12 » ou « 3 mars, 08:00 ».
    #[must_use]
    pub fn relative(seconds: i64, now: i64) -> String {
        format!("{}, {}", Self::day(seconds, now), Self::at(seconds).time())
    }

    /// Jour vu depuis maintenant : « Aujourd'hui », « Hier » ou « 3 mars ».
    #[must_use]
    pub fn day(seconds: i64, now: i64) -> String {
        let then = Self::at(seconds);
        let same_day = |other: Self| (then.day, then.month) == (other.day, other.month);
        let near = (now - seconds).abs() < 3 * DAY;
        if near && same_day(Self::at(now)) {
            "Aujourd'hui".to_owned()
        } else if near && same_day(Self::at(now - DAY)) {
            "Hier".to_owned()
        } else {
            then.short_date()
        }
    }

    /// Heure de Paris, `seconds` après le 1er janvier 1970 en temps universel.
    #[must_use]
    pub fn at(seconds: i64) -> Self {
        let (year, ..) = date(seconds.div_euclid(DAY));
        let summer = last_sunday(year, 3) * DAY + HOUR..last_sunday(year, 10) * DAY + HOUR;
        let summer = summer.contains(&seconds);
        let offset = if summer { 2 } else { 1 };
        let local = seconds.saturating_add(offset * HOUR);
        let days = local.div_euclid(DAY);
        let (_, month, day) = date(days);
        Self {
            summer,
            hour: local.rem_euclid(DAY) / HOUR,
            minute: local.rem_euclid(HOUR) / 60,
            weekday: weekday(days),
            day,
            month,
        }
    }

    /// Vrai de 7 h à 20 h : les couleurs de jour se lisent alors mieux.
    #[must_use]
    pub fn is_day(&self) -> bool {
        (7..20).contains(&self.hour)
    }

    /// Minute, de 0 à 59.
    #[must_use]
    pub fn minute(&self) -> usize {
        usize::try_from(self.minute).unwrap_or(0)
    }

    /// Heure, de 0 à 23.
    #[must_use]
    pub fn hour(&self) -> usize {
        usize::try_from(self.hour).unwrap_or(0)
    }

    /// Jour de la semaine, de 0 pour lundi à 6.
    #[must_use]
    pub fn weekday(&self) -> usize {
        usize::try_from(self.weekday).unwrap_or(0)
    }

    /// Par exemple « Vendredi ».
    #[must_use]
    pub fn weekday_name(&self) -> &'static str {
        name(&WEEKDAYS, self.weekday)
    }

    /// Secondes depuis 1970 quand il sera cette minute de la journée, `ahead` jours après celui
    /// de `seconds`. Une heure sautée au printemps compte comme la suivante ; une heure qui
    /// revient en automne, comme la première des deux.
    #[must_use]
    pub fn moment(seconds: i64, ahead: u8, minute: u16) -> i64 {
        let offset = |at: i64| HOUR * if Self::at(at).summer { 2 } else { 1 };
        let today = seconds.saturating_add(offset(seconds)).div_euclid(DAY);
        let local = (today + i64::from(ahead)) * DAY + i64::from(minute) * 60;
        let summer = local - 2 * HOUR;
        if offset(summer) == 2 * HOUR {
            summer
        } else {
            local - HOUR
        }
    }

    /// Vrai à l'heure d'été.
    #[must_use]
    pub fn is_summer(&self) -> bool {
        self.summer
    }

    /// Par exemple « 16:10 ».
    #[must_use]
    pub fn time(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// Par exemple « Vendredi 1er janvier ».
    #[must_use]
    pub fn date(&self) -> String {
        format!("{} {}", name(&WEEKDAYS, self.weekday), self.short_date())
    }

    /// Par exemple « 1er janvier ».
    #[must_use]
    pub fn short_date(&self) -> String {
        let suffix = if self.day == 1 { "er" } else { "" };
        format!("{}{suffix} {}", self.day, name(&MONTHS, self.month - 1))
    }
}

fn name(names: &[&'static str], index: i64) -> &'static str {
    let index = usize::try_from(index).unwrap_or(usize::MAX);
    names.get(index).copied().unwrap_or_default()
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
    fn finds_the_moment_of_an_hour() {
        let friday = 1_798_830_779; // vendredi 1er janvier, 20:12
        for (from, ahead, minute, expected) in [
            (friday, 0, 7 * 60 + 15, "Vendredi 1er janvier 07:15"),
            (friday, 1, 7 * 60 + 15, "Samedi 2 janvier 07:15"),
            (friday, 7, 0, "Vendredi 8 janvier 00:00"),
            // La nuit du passage à l'heure d'été, puis celle de l'heure d'hiver.
            (1_806_195_599, 0, 2 * 60 + 30, "Dimanche 28 mars 03:30"),
            (1_806_195_599, 0, 7 * 60, "Dimanche 28 mars 07:00"),
            (1_824_944_399, 0, 7 * 60, "Dimanche 31 octobre 07:00"),
        ] {
            assert_eq!(text(Clock::moment(from, ahead, minute)), expected);
        }
        // 02:30 existe deux fois ce jour-là : la première compte.
        let twice = Clock::moment(1_824_944_399, 0, 2 * 60 + 30);
        assert!(twice < 1_824_944_400);
    }

    #[test]
    fn says_today_and_yesterday() {
        let now = 1_798_830_779; // vendredi 1er janvier, 20:12
        for (ago, expected) in [
            (600, "Aujourd'hui, 20:02"),
            (20 * 3600, "Aujourd'hui, 00:12"),
            (21 * 3600, "Hier, 23:12"),
            (45 * 3600, "30 décembre, 23:12"),
            (366 * 86_400, "31 décembre, 20:12"),
        ] {
            assert_eq!(Clock::relative(now - ago, now), expected);
        }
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

//! Les réveils de l'utilisateur, allumés ou non.

use appli::{
    alarm::{Alarm, DAY, MOST},
    clock::Clock,
};

const SHORT: [&str; 7] = ["lun", "mar", "mer", "jeu", "ven", "sam", "dim"];
const LONG: [&str; 7] = [
    "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
];
const WEEK_END: u8 = 0b110_0000;
const ALL: u8 = 0b111_1111;

/// Un réveil de la liste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub alarm: Alarm,
    pub on: bool,
}

impl Entry {
    pub fn new(minute: u16) -> Self {
        Self {
            alarm: Alarm {
                minute,
                ..Alarm::default()
            },
            on: true,
        }
    }

    /// Allume le réveil. Sans jour choisi, il sonnera la prochaine fois qu'il sera cette heure.
    pub fn arm(&mut self, now: i64) {
        self.on = true;
        if self.alarm.days == 0 {
            let moments = [0, 1].map(|ahead| Clock::moment(now, ahead, self.alarm.minute));
            self.alarm.once = moments.into_iter().find(|at| *at > now).unwrap_or(0);
        } else {
            self.alarm.once = 0;
        }
    }

    pub fn time(&self) -> String {
        time(self.alarm.minute)
    }

    /// Quand il sonne, en quelques mots.
    pub fn words(&self, now: i64) -> String {
        if self.alarm.days != 0 {
            return days(self.alarm.days);
        }
        let today = Clock::at(now).weekday() == Clock::at(self.alarm.once).weekday();
        match (self.on, today) {
            (false, _) => "Une fois",
            (true, true) => "Une fois, aujourd'hui",
            (true, false) => "Une fois, demain",
        }
        .to_owned()
    }
}

/// « 07:15 ».
pub fn time(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// « Du lundi au samedi », « Lun, mer et ven ».
fn days(days: u8) -> String {
    if days & ALL == ALL {
        return "Tous les jours".to_owned();
    }
    if days == WEEK_END {
        return "Le week-end".to_owned();
    }
    let chosen = |index: usize| days >> index & 1 == 1;
    let picked: Vec<usize> = (0..7).filter(|index| chosen(*index)).collect();
    let name = |names: [&'static str; 7], index: usize| names.get(index).copied().unwrap_or("");
    let words = match picked.as_slice() {
        [] => String::new(),
        [only] => name(LONG, *only).to_owned(),
        [first, .., last] if picked.len() > 2 && last - first + 1 == picked.len() => {
            format!("du {} au {}", name(LONG, *first), name(LONG, *last))
        }
        [others @ .., last] => {
            let others: Vec<_> = others.iter().map(|index| name(SHORT, *index)).collect();
            format!("{} et {}", others.join(", "), name(SHORT, *last))
        }
    };
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// Tous les réveils, rangés par heure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List(pub Vec<Entry>);

impl List {
    /// Une ligne abîmée est ignorée.
    pub fn parse(text: &str) -> Self {
        let read = |line: &str| {
            let mut words = line.split(' ');
            let entry = Entry {
                alarm: Alarm {
                    minute: words.next()?.parse().ok().filter(|m| *m < DAY)?,
                    days: words.next()?.parse().ok().filter(|days| *days <= ALL)?,
                    once: words.next()?.parse().ok().filter(|once| *once >= 0)?,
                },
                on: words.next()? == "oui",
            };
            Some(entry)
        };
        Self(text.lines().filter_map(read).take(MOST).collect())
    }

    pub fn to_text(&self) -> String {
        let line = |entry: &Entry| {
            let Alarm { minute, days, once } = entry.alarm;
            let on = if entry.on { "oui" } else { "non" };
            format!("{minute} {days} {once} {on}\n")
        };
        self.0.iter().map(line).collect()
    }

    pub fn is_full(&self) -> bool {
        self.0.len() >= MOST
    }

    pub fn sort(&mut self) {
        self.0.sort_by_key(|entry| entry.alarm.minute);
    }

    /// Éteint ceux qui ne sonnaient qu'une fois, et qui l'ont fait. Vrai s'il y en a.
    pub fn retire(&mut self, now: i64) -> bool {
        let mut changed = false;
        for entry in &mut self.0 {
            if entry.on && entry.alarm.days == 0 && entry.alarm.once <= now {
                entry.on = false;
                changed = true;
            }
        }
        changed
    }

    /// Ceux qui doivent sonner.
    pub fn active(&self) -> Vec<Alarm> {
        let active = self.0.iter().filter(|entry| entry.on);
        active.map(|entry| entry.alarm).collect()
    }

    /// Prochaine sonnerie.
    pub fn next(&self, now: i64) -> Option<i64> {
        let active = self.active();
        active.iter().filter_map(|alarm| alarm.next(now)).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRIDAY: i64 = 1_798_830_779; // vendredi 1er janvier 2027, 20:12

    #[test]
    fn days_read_well() {
        for (chosen, words) in [
            (ALL, "Tous les jours"),
            (0b001_1111, "Du lundi au vendredi"),
            (0b011_1111, "Du lundi au samedi"),
            (WEEK_END, "Le week-end"),
            (0b100_0000, "Dimanche"),
            (0b001_0101, "Lun, mer et ven"),
            (0b000_0011, "Lun et mar"),
        ] {
            assert_eq!(days(chosen), words);
        }
    }

    #[test]
    fn a_single_ring_is_for_the_next_time() {
        let mut entry = Entry::new(7 * 60);
        entry.arm(FRIDAY);
        assert_eq!(entry.words(FRIDAY), "Une fois, demain");
        entry.alarm.minute = 21 * 60;
        entry.arm(FRIDAY);
        assert_eq!(entry.words(FRIDAY), "Une fois, aujourd'hui");
        let once = entry.alarm.once;
        let mut list = List(vec![entry]);
        assert!(!list.retire(once - 1) && list.next(FRIDAY) == Some(once));
        assert!(list.retire(once) && !list.retire(once));
        assert_eq!(list.active(), Vec::new());
    }

    #[test]
    fn the_file_survives_damage() {
        let mut entry = Entry::new(435);
        entry.alarm.days = 31;
        entry.on = false;
        let list = List(vec![entry, Entry::new(0)]);
        assert_eq!(List::parse(&list.to_text()), list);
        let text = format!("1440 0 0 oui\n5 128 0 oui\nbonjour\n{}", list.to_text());
        assert_eq!(List::parse(&text), list);
    }
}

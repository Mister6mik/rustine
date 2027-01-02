//! Les réveils : le système les garde et sonne, même si leur appli est fermée, plantée, ou pas
//! encore lancée après un redémarrage.

use std::{
    fmt::Write,
    fs, io,
    path::{Path, PathBuf},
};

use appli::{
    alarm::{Alarm, DAY, MOST},
    file,
};

use crate::log::log;

/// Une ligne par réveil, et où en est le système.
pub const FILE: &str = "/data/reveils";

/// « Encore 10 minutes », en secondes.
pub const SNOOZE: i64 = 600;
/// Un réveil manqué depuis plus longtemps ne sonne plus : il se dit dans le volet.
const LATE: i64 = 1800;
/// Sonneries laissées sans réponse avant d'abandonner.
const ROUNDS: u8 = 3;

/// Une sonnerie prévue, ou en cours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    /// Moment où elle commence, en secondes depuis 1970.
    pub at: i64,
    /// Heure voulue au départ : un réveil repoussé garde la sienne.
    pub wanted: i64,
    /// Sonneries restées sans réponse juste avant celle-là.
    pub ignored: u8,
}

impl Ring {
    /// Vrai si l'utilisateur, ou personne, l'a repoussée.
    pub fn is_snoozed(&self) -> bool {
        self.at != self.wanted
    }
}

/// Ce qui vient d'arriver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// C'est l'heure.
    Ring(Ring),
    /// Le téléphone était éteint à ce moment.
    Missed(i64),
}

/// Tous les réveils.
#[derive(Debug, Default)]
pub struct Alarms {
    /// Où les garder, dès que `/data` est ouverte.
    path: Option<PathBuf>,
    list: Vec<Alarm>,
    /// Ce qui devait sonner jusque-là est réglé.
    after: i64,
    snoozed: Option<Ring>,
}

impl Alarms {
    /// Relit ce qui est gardé là.
    pub fn open(&mut self, path: &Path) {
        match fs::read_to_string(path) {
            Ok(text) => self.parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => log(&format!("reveils : {e}")),
        }
        self.path = Some(path.to_owned());
    }

    /// Une ligne abîmée est ignorée.
    fn parse(&mut self, text: &str) {
        for line in text.lines() {
            let mut words = line.split(' ');
            let key = words.next();
            let numbers: Option<Vec<i64>> = words.map(|word| word.parse().ok()).collect();
            match (key, numbers.as_deref()) {
                (Some("regle"), Some([after])) => self.after = *after,
                (Some("repousse"), Some([at, wanted, ignored])) => {
                    self.snoozed = Some(Ring {
                        at: *at,
                        wanted: *wanted,
                        ignored: u8::try_from(*ignored).unwrap_or(0),
                    });
                }
                (Some("reveil"), Some([minute, days, once])) => {
                    let minute = u16::try_from(*minute).ok().filter(|minute| *minute < DAY);
                    let days = u8::try_from(*days).ok().filter(|days| *days < 128);
                    if let (Some(minute), Some(days)) = (minute, days)
                        && self.list.len() < MOST
                    {
                        self.list.push(Alarm {
                            minute,
                            days,
                            once: *once,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn to_text(&self) -> String {
        let mut text = format!("regle {}\n", self.after);
        // Écrire dans une chaîne ne peut pas échouer.
        if let Some(Ring {
            at,
            wanted,
            ignored,
        }) = self.snoozed
        {
            let _ = writeln!(text, "repousse {at} {wanted} {ignored}");
        }
        for Alarm { minute, days, once } in &self.list {
            let _ = writeln!(text, "reveil {minute} {days} {once}");
        }
        text
    }

    fn save(&self) {
        if let Some(path) = &self.path
            && let Err(e) = file::replace(path, self.to_text().as_bytes())
        {
            log(&format!("reveils : {e}"));
        }
    }

    /// Remplace les réveils par ceux de l'appli.
    pub fn set(&mut self, alarms: Vec<Alarm>, now: i64) {
        if self.list == alarms {
            return;
        }
        log(&format!("reveils : {}", alarms.len()));
        self.list = alarms;
        // Un réveil ajouté ne sonne pas pour une heure déjà passée.
        self.after = now;
        self.save();
    }

    /// Prochaine sonnerie.
    pub fn next(&self) -> Option<Ring> {
        let listed = self.list.iter().filter_map(|alarm| alarm.next(self.after));
        let listed = listed.map(|at| Ring {
            at,
            wanted: at,
            ignored: 0,
        });
        listed.chain(self.snoozed).min_by_key(|ring| ring.at)
    }

    /// Moment où le réveil repoussé sonnera de nouveau.
    pub fn snoozed(&self) -> Option<i64> {
        self.snoozed.map(|ring| ring.at)
    }

    /// À appeler au moins chaque seconde. Une sonnerie est redite tant qu'on n'y a pas
    /// répondu : un redémarrage ne la fait pas oublier.
    pub fn look(&mut self, now: i64) -> Option<News> {
        let ring = self.next().filter(|ring| ring.at <= now)?;
        if now - ring.at <= LATE {
            return Some(News::Ring(ring));
        }
        self.stop(now);
        Some(News::Missed(ring.wanted))
    }

    /// L'utilisateur est réveillé.
    pub fn stop(&mut self, now: i64) {
        self.after = self.after.max(now);
        self.snoozed = None;
        self.save();
    }

    /// L'utilisateur veut dormir encore un peu.
    pub fn snooze(&mut self, ring: Ring, now: i64) {
        self.put_off(ring, 0, now);
    }

    fn put_off(&mut self, ring: Ring, ignored: u8, now: i64) {
        self.after = self.after.max(now);
        self.snoozed = Some(Ring {
            at: now + SNOOZE,
            ignored,
            ..ring
        });
        self.save();
    }

    /// Personne n'a répondu. Renvoie faux s'il ne sert plus à rien d'insister.
    pub fn ignore(&mut self, ring: Ring, now: i64) -> bool {
        let ignored = ring.ignored.saturating_add(1);
        if ignored >= ROUNDS {
            self.stop(now);
            return false;
        }
        self.put_off(ring, ignored, now);
        true
    }

    /// L'utilisateur est réveillé avant la fin des dix minutes.
    pub fn forget_snooze(&mut self) {
        if self.snoozed.take().is_some() {
            log("reveil repousse oublie");
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    const EVENING: i64 = 1_798_830_779; // vendredi 1er janvier 2027, 20:12
    const MORNING: i64 = 1_798_870_500; // samedi 2 janvier, 07:15

    fn daily() -> Alarms {
        let mut alarms = Alarms::default();
        let alarm = Alarm {
            minute: 7 * 60 + 15,
            days: 127,
            once: 0,
        };
        alarms.set(vec![alarm], EVENING);
        alarms
    }

    fn ring(at: i64) -> Ring {
        Ring {
            at,
            wanted: at,
            ignored: 0,
        }
    }

    #[test]
    fn rings_until_it_is_answered() {
        let mut alarms = daily();
        assert_eq!(alarms.look(MORNING - 1), None);
        for now in [MORNING, MORNING + 5, MORNING + LATE] {
            assert_eq!(alarms.look(now), Some(News::Ring(ring(MORNING))));
        }
        alarms.stop(MORNING + 20);
        assert_eq!(alarms.look(MORNING + 21), None);
        assert_eq!(alarms.next(), Some(ring(MORNING + 86_400)));
    }

    #[test]
    fn a_snoozed_alarm_comes_back_with_its_hour() {
        let mut alarms = daily();
        alarms.snooze(ring(MORNING), MORNING + 30);
        assert_eq!(alarms.look(MORNING + 60), None);
        let again = Ring {
            at: MORNING + 30 + SNOOZE,
            ..ring(MORNING)
        };
        assert!(again.is_snoozed());
        assert_eq!(alarms.look(again.at), Some(News::Ring(again)));
        alarms.forget_snooze();
        assert_eq!(alarms.look(again.at), None);
    }

    #[test]
    fn gives_up_after_three_silent_rounds() {
        let mut alarms = daily();
        let mut now = MORNING;
        for insists in [true, true, false] {
            let Some(News::Ring(ring)) = alarms.look(now) else {
                unreachable!("il doit sonner");
            };
            assert_eq!(alarms.ignore(ring, now), insists);
            now += SNOOZE;
        }
        assert_eq!(alarms.look(now), None);
        assert_eq!(alarms.next(), Some(ring(MORNING + 86_400)));
    }

    #[test]
    fn a_phone_turned_on_too_late_says_so_once() {
        let mut alarms = daily();
        let late = MORNING + LATE + 1;
        assert_eq!(alarms.look(late), Some(News::Missed(MORNING)));
        assert_eq!(alarms.look(late), None);
    }

    #[test]
    fn survives_a_restart() -> io::Result<()> {
        let path = env::temp_dir().join(format!("rustine-reveils-{}", process::id()));
        let mut alarms = daily();
        alarms.path = Some(path.clone());
        alarms.snooze(ring(MORNING), MORNING);
        let mut again = Alarms::default();
        again.open(&path);
        assert_eq!(again.list, alarms.list);
        assert_eq!(again.next(), alarms.next());
        assert!(again.snoozed().is_some());
        fs::write(
            &path,
            "regle demain\nreveil 1440 1 0\nreveil 5\nrepousse 1\n",
        )?;
        let mut broken = Alarms::default();
        broken.open(&path);
        assert_eq!(broken.next(), None);
        fs::remove_file(path)
    }

    #[test]
    fn a_new_alarm_ignores_the_past() {
        let mut alarms = daily();
        let missed = Alarm {
            minute: 20 * 60,
            days: 127,
            once: 0,
        };
        alarms.set(vec![missed], EVENING);
        assert_eq!(alarms.look(EVENING), None);
    }
}

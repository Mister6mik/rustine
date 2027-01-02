//! Le minuteur.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Durée la plus longue : un tour de cadran.
pub const MAX_MINUTES: u32 = 60;
const DEFAULT_MINUTES: u32 = 10;
const SECOND: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Running,
    Paused,
    Done,
}

#[derive(Clone, Copy, Debug)]
enum Progress {
    Idle,
    Running { end: Instant },
    Paused { left: Duration },
    Done,
}

#[derive(Debug)]
pub struct Timer {
    minutes: u32,
    progress: Progress,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            minutes: DEFAULT_MINUTES,
            progress: Progress::Idle,
        }
    }
}

impl Timer {
    pub fn state(&self) -> State {
        match self.progress {
            Progress::Idle => State::Idle,
            Progress::Running { .. } => State::Running,
            Progress::Paused { .. } => State::Paused,
            Progress::Done => State::Done,
        }
    }

    pub fn minutes(&self) -> u32 {
        self.minutes
    }

    /// Règle la durée, d'une minute à un tour de cadran.
    pub fn set(&mut self, minutes: u32) {
        self.minutes = minutes.clamp(1, MAX_MINUTES);
    }

    /// Une minute de plus ou de moins.
    pub fn adjust(&mut self, more: bool) {
        self.set(if more {
            self.minutes + 1
        } else {
            self.minutes - 1
        });
    }

    /// Règle la durée avec le doigt, arrivé devant ce point du cadran. Le zéro et le
    /// soixante sont au même endroit : la pastille s'y arrête au lieu de refaire un tour.
    pub fn turn_to(&mut self, point: u32) {
        let (from, to) = (self.minutes, point % MAX_MINUTES);
        let far = from.abs_diff(to) > MAX_MINUTES / 2;
        self.set(match far {
            true if from > to => MAX_MINUTES,
            true => 1,
            false => to,
        });
    }

    fn total(&self) -> Duration {
        SECOND * 60 * self.minutes
    }

    fn left(&self) -> Duration {
        match self.progress {
            Progress::Idle => self.total(),
            Progress::Running { end } => end.saturating_duration_since(Instant::now()),
            Progress::Paused { left } => left,
            Progress::Done => Duration::ZERO,
        }
    }

    /// Secondes restantes, arrondies au-dessus : « 00:00 » ne s'affiche qu'à la fin.
    fn seconds(&self) -> u64 {
        self.left()
            .as_millis()
            .div_ceil(1000)
            .try_into()
            .unwrap_or(0)
    }

    /// Par exemple « 04:37 ».
    pub fn figures(&self) -> String {
        let seconds = self.seconds();
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }

    /// Point du cadran, qui vaut une heure : les minutes restantes, arrondies au-dessus.
    pub fn position(&self) -> usize {
        usize::try_from(self.seconds().div_ceil(60)).unwrap_or(0)
    }

    /// Temps restant, en mots.
    pub fn words(&self) -> String {
        match self.seconds().div_ceil(60) {
            0 | 1 => "Encore une minute au plus".to_owned(),
            minutes => format!("Encore {minutes} minutes"),
        }
    }

    /// Prochain changement de ces mots.
    pub fn next_words(&self) -> Option<Instant> {
        let end = self.end()?;
        let minutes = u32::try_from(self.seconds().div_ceil(60).checked_sub(1)?).ok()?;
        end.checked_sub(SECOND * 60 * minutes)
    }

    /// Écrit la durée réglée et l'état : l'heure de la fin, ou le temps restant.
    pub fn to_text(&self) -> String {
        let progress = match self.progress {
            Progress::Running { .. } => {
                format!("fin {}", (since_epoch() + self.left()).as_millis())
            }
            Progress::Paused { left } => format!("reste {}", left.as_millis()),
            // Déjà passée : relu, il sonne de nouveau tant que personne ne l'a arrêté.
            Progress::Done => "fin 0".to_owned(),
            Progress::Idle => "repos 0".to_owned(),
        };
        format!("{} {progress}", self.minutes)
    }

    /// Relit cet état. Un minuteur terminé pendant que l'appli était arrêtée sonne aussitôt.
    pub fn parse(text: &str) -> Option<Self> {
        let mut words = text.split(' ');
        let mut timer = Self::default();
        timer.set(words.next()?.parse().ok()?);
        let progress = words.next()?;
        let time = Duration::from_millis(words.next()?.parse().ok()?);
        timer.progress = match progress {
            "fin" => {
                let left = time.saturating_sub(since_epoch()).min(timer.total());
                let end = Instant::now() + left;
                Progress::Running { end }
            }
            "reste" => Progress::Paused {
                left: time.min(timer.total()),
            },
            _ => Progress::Idle,
        };
        Some(timer)
    }

    pub fn start(&mut self) {
        let end = Instant::now() + self.total();
        self.progress = Progress::Running { end };
    }

    pub fn pause(&mut self) {
        let left = self.left();
        self.progress = Progress::Paused { left };
    }

    pub fn resume(&mut self) {
        let end = Instant::now() + self.left();
        self.progress = Progress::Running { end };
    }

    pub fn cancel(&mut self) {
        self.progress = Progress::Idle;
    }

    /// Moment de la fin.
    pub fn end(&self) -> Option<Instant> {
        match self.progress {
            Progress::Running { end } => Some(end),
            _ => None,
        }
    }

    /// Passe à « terminé » si c'est l'heure. Vrai une seule fois.
    pub fn finish(&mut self) -> bool {
        let finished = self.end().is_some_and(|end| end <= Instant::now());
        if finished {
            self.progress = Progress::Done;
        }
        finished
    }

    /// Prochain changement des chiffres.
    pub fn next_change(&self) -> Option<Instant> {
        let end = self.end()?;
        let seconds = u32::try_from(self.seconds().saturating_sub(1)).unwrap_or(0);
        end.checked_sub(SECOND * seconds)
    }

    #[cfg(test)]
    pub fn skip(&mut self, time: Duration) {
        if let Progress::Running { end } = &mut self.progress {
            *end -= time;
        }
    }
}

fn since_epoch() -> Duration {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_stop() {
        let parsed = |timer: &Timer| Timer::parse(&timer.to_text());
        let mut timer = Timer::default();
        timer.set(25);
        timer.start();
        timer.skip(Duration::from_secs(100));
        assert_eq!(timer.words(), "Encore 24 minutes");
        let again = parsed(&timer).unwrap_or_default();
        assert_eq!(
            (again.state(), again.words()),
            (State::Running, timer.words())
        );
        timer.pause();
        let again = parsed(&timer).unwrap_or_default();
        assert_eq!(
            (again.state(), again.figures()),
            (State::Paused, timer.figures())
        );
        let mut late = Timer::parse("10 fin 5").unwrap_or_default();
        assert!(late.finish());
        // Arrêtée pendant qu'elle sonnait, l'appli sonne encore à son retour.
        let mut ringing = parsed(&late).unwrap_or_default();
        assert!(ringing.finish());
        ringing.cancel();
        assert_eq!(parsed(&ringing).unwrap_or_default().state(), State::Idle);
        for damaged in ["", "10", "10 fin", "x fin 5", "10 fin -1"] {
            assert!(Timer::parse(damaged).is_none(), "{damaged}");
        }
    }

    #[test]
    fn counts_down_then_finishes_once() {
        let mut timer = Timer::default();
        timer.adjust(false);
        assert_eq!(timer.figures(), "09:00");
        timer.start();
        assert_eq!((timer.figures().as_str(), timer.position()), ("09:00", 9));
        timer.skip(Duration::from_secs(8 * 60 + 30));
        assert_eq!((timer.figures().as_str(), timer.position()), ("00:30", 1));
        timer.pause();
        assert!(!timer.finish() && timer.end().is_none());
        timer.resume();
        timer.skip(Duration::from_secs(31));
        assert!(timer.finish());
        assert!(!timer.finish());
        assert_eq!(timer.state(), State::Done);
    }

    #[test]
    fn stays_within_one_turn() {
        let mut timer = Timer::default();
        for _ in 0..100 {
            timer.adjust(true);
        }
        assert_eq!(timer.minutes(), MAX_MINUTES);
        for _ in 0..100 {
            timer.adjust(false);
        }
        assert_eq!(timer.minutes(), 1);
        timer.turn_to(20);
        timer.turn_to(45);
        assert_eq!(timer.minutes(), 45);
        timer.turn_to(58);
        timer.turn_to(2);
        assert_eq!(timer.minutes(), MAX_MINUTES);
        timer.turn_to(50);
        timer.turn_to(25);
        timer.turn_to(0);
        timer.turn_to(59);
        assert_eq!(timer.minutes(), 1);
    }
}

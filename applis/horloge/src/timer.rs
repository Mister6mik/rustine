//! Le minuteur.

use std::time::{Duration, Instant};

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

    /// Une minute de plus ou de moins.
    pub fn adjust(&mut self, more: bool) {
        let minutes = if more {
            self.minutes + 1
        } else {
            self.minutes - 1
        };
        self.minutes = minutes.clamp(1, MAX_MINUTES);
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

    /// Point du cadran : 60 au départ, 0 à la fin.
    pub fn position(&self) -> usize {
        let position = (self.seconds() * 60).div_ceil(u64::from(self.minutes) * 60);
        usize::try_from(position.min(59)).unwrap_or(0)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_then_finishes_once() {
        let mut timer = Timer::default();
        timer.adjust(false);
        assert_eq!(timer.figures(), "09:00");
        timer.start();
        assert_eq!((timer.figures().as_str(), timer.position()), ("09:00", 59));
        timer.skip(Duration::from_secs(8 * 60 + 30));
        assert_eq!((timer.figures().as_str(), timer.position()), ("00:30", 4));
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
    }
}

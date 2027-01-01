//! Le chronomètre.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TENTH: Duration = Duration::from_millis(100);

#[derive(Debug, Default)]
pub struct Stopwatch {
    /// Temps déjà compté avant le dernier départ.
    before: Duration,
    started: Option<Instant>,
    /// Durée de chaque tour.
    laps: Vec<Duration>,
}

impl Stopwatch {
    pub fn is_running(&self) -> bool {
        self.started.is_some()
    }

    pub fn elapsed(&self) -> Duration {
        self.before + self.started.map_or(Duration::ZERO, |start| start.elapsed())
    }

    pub fn laps(&self) -> &[Duration] {
        &self.laps
    }

    /// Écrit le temps compté, l'heure du départ ou zéro, puis les tours. En millisecondes.
    pub fn to_text(&self) -> String {
        let started = self.started.map_or(0, |start| {
            since_epoch().saturating_sub(start.elapsed()).as_millis()
        });
        let laps = self.laps.iter().map(Duration::as_millis);
        let times: Vec<_> = [self.before.as_millis(), started]
            .into_iter()
            .chain(laps)
            .map(|time| time.to_string())
            .collect();
        times.join(" ")
    }

    /// Relit cet état : un chronomètre lancé a continué pendant l'arrêt.
    pub fn parse(text: &str) -> Option<Self> {
        let times: Option<Vec<_>> = text
            .split(' ')
            .map(|time| Some(Duration::from_millis(time.parse().ok()?)))
            .collect();
        let times = times?;
        let (before, others) = times.split_first()?;
        let (started, laps) = others.split_first()?;
        let mut watch = Self {
            before: *before,
            started: None,
            laps: laps.to_vec(),
        };
        if !started.is_zero() {
            watch.before = watch
                .before
                .checked_add(since_epoch().saturating_sub(*started))?;
            watch.start();
        }
        Some(watch)
    }

    pub fn start(&mut self) {
        self.started = Some(Instant::now());
    }

    pub fn stop(&mut self) {
        self.before = self.elapsed();
        self.started = None;
    }

    /// Termine un tour.
    pub fn lap(&mut self) {
        let previous: Duration = self.laps.iter().sum();
        self.laps.push(self.elapsed().saturating_sub(previous));
    }

    /// Prochain changement du chiffre des dixièmes.
    pub fn next_change(&self) -> Option<Instant> {
        let start = self.started?;
        let shown = u32::try_from(self.elapsed().as_millis() / 100).unwrap_or(u32::MAX - 1);
        Some(start + (TENTH * (shown + 1)).saturating_sub(self.before))
    }

    #[cfg(test)]
    pub fn skip(&mut self, time: Duration) {
        self.before += time;
    }
}

/// Par exemple « 00:42,3 », puis « 120:05 » quand les dixièmes ne tiennent plus.
pub fn figures(time: Duration) -> String {
    let seconds = time.as_secs();
    let (minutes, seconds) = (seconds / 60, seconds % 60);
    if minutes < 100 {
        format!("{minutes:02}:{seconds:02},{}", time.subsec_millis() / 100)
    } else {
        format!("{minutes}:{seconds:02}")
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
        let mut watch = Stopwatch::default();
        watch.start();
        watch.skip(Duration::from_secs(61));
        watch.lap();
        let again = Stopwatch::parse(&watch.to_text()).unwrap_or_default();
        assert!(again.is_running() && again.laps().len() == 1);
        assert!(again.elapsed().abs_diff(watch.elapsed()) < TENTH);
        watch.stop();
        let again = Stopwatch::parse(&watch.to_text()).unwrap_or_default();
        assert!(!again.is_running());
        assert!(Stopwatch::parse("12").is_none() && Stopwatch::parse("1 x").is_none());
    }

    #[test]
    fn laps_add_up_and_survive_a_stop() {
        let mut watch = Stopwatch::default();
        watch.skip(Duration::from_millis(15_100));
        watch.lap();
        watch.skip(Duration::from_millis(14_800));
        watch.lap();
        let laps: Vec<_> = watch.laps().iter().map(|lap| figures(*lap)).collect();
        assert_eq!(laps, ["00:15,1", "00:14,8"]);
        watch.start();
        assert!(watch.next_change() > Some(Instant::now()));
        watch.stop();
        assert!(watch.elapsed() >= Duration::from_millis(29_900));
        assert_eq!(watch.next_change(), None);
    }

    #[test]
    fn figures_always_fit() {
        assert_eq!(figures(Duration::from_millis(42_399)), "00:42,3");
        assert_eq!(figures(Duration::from_secs(99 * 60 + 59)), "99:59,0");
        assert_eq!(figures(Duration::from_secs(120 * 60 + 5)), "120:05");
    }
}

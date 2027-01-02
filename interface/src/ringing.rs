//! L'écran d'un réveil qui sonne : l'heure en très grand, et deux boutons qu'on trouve les yeux
//! à moitié fermés.

use std::time::{Duration, Instant};

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    clock::Clock,
    text::{self, Style},
    theme::{self, Color, MARGIN},
    widgets::{Press, Touch},
};
use son::LOUDEST;

use crate::{
    alarms::Ring,
    app::BAR,
    poster::{INK, PALE, PATCH},
};

/// Une sonnerie et une vibration à ce rythme.
const EVERY: Duration = Duration::from_secs(1);
/// Le son monte pendant ce temps.
const RISE: Duration = Duration::from_secs(30);
/// Sans réponse, le réveil se repousse tout seul.
const LIMIT: Duration = Duration::from_secs(300);
/// Un appui pendant ce temps visait l'écran d'avant.
const GRACE: Duration = Duration::from_millis(700);
/// Un réveil s'entend, même si les sons sont coupés ou très bas.
const AUDIBLE: u8 = 6;

/// L'heure, sur toute la largeur.
const HOUR: Style = Style {
    size: 128.0,
    line: 112.0,
    spacing: -0.05,
    ..text::TITLE.exactly(1.0)
};
const SNOOZE: Style = Style {
    size: 28.0,
    line: 36.0,
    ..text::LABEL
};
const ROOM: f32 = WIDTH - 2.0 * MARGIN;

/// Ce que l'utilisateur répond.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Snooze,
    Stop,
}

/// Une sonnerie en cours.
#[derive(Debug)]
pub struct Ringing {
    pub ring: Ring,
    since: Instant,
    next: Instant,
    press: Press,
    buttons: [Rect; 2],
    shown: Option<(Clock, Option<usize>)>,
}

impl Ringing {
    pub fn new(ring: Ring) -> Self {
        let now = Instant::now();
        Self {
            ring,
            since: now,
            next: now,
            press: Press::default(),
            buttons: [Rect::default(); 2],
            shown: None,
        }
    }

    /// Assez ancienne pour qu'un appui compte.
    #[cfg(test)]
    pub fn settle(&mut self) {
        self.since = self.since.checked_sub(GRACE).unwrap_or(self.since);
    }

    /// Papier et encre, pour la barre d'état.
    pub fn colors() -> (Color, Color) {
        (PATCH, INK)
    }

    /// Prochaine note.
    pub fn deadline(&self) -> Instant {
        self.next
    }

    /// Vrai si personne n'a répondu depuis trop longtemps.
    pub fn is_ignored(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= LIMIT
    }

    /// Volume et durée de vibration, si c'est le moment de sonner. `usual` est le volume choisi
    /// par l'utilisateur.
    pub fn beat(&mut self, now: Instant, usual: u8) -> Option<(u8, u16)> {
        if now < self.next {
            return None;
        }
        self.next = now + EVERY;
        let part = now.saturating_duration_since(self.since).as_secs_f32() / RISE.as_secs_f32();
        let part = part.min(1.0);
        let loudest = f32::from(usual.clamp(AUDIBLE, LOUDEST));
        // Entre 1 et 10, et entre 100 et 600.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let beat = (
            (1.0 + (loudest - 1.0) * part).round() as u8,
            (100.0 + 500.0 * part) as u16,
        );
        Some(beat)
    }

    pub fn touch(&mut self, touch: Touch, now: Instant) -> Option<Answer> {
        if now.saturating_duration_since(self.since) < GRACE {
            return None;
        }
        Some(match self.press.handle(touch, &self.buttons)? {
            0 => Answer::Snooze,
            _ => Answer::Stop,
        })
    }

    pub fn draw(&mut self, canvas: &mut Canvas, clock: Clock, full: bool) {
        let held = self.press.current();
        let wanted = Some((clock, held));
        if !full && self.shown == wanted {
            return;
        }
        self.shown = wanted;
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, BAR, WIDTH, height - BAR), PATCH);

        let stop = Rect::new(MARGIN, height - MARGIN - 64.0, ROOM, 64.0);
        let snooze = Rect::new(MARGIN, stop.y - 12.0 - 88.0, ROOM, 88.0);
        self.buttons = [snooze, stop];
        let (paper, ink) = if held == Some(0) {
            (PALE, INK)
        } else {
            (INK, PALE)
        };
        canvas.rounded(snooze, theme::RADIUS, paper);
        let words = "Encore 10 minutes";
        let style = canvas.fitted(SNOOZE, words, ROOM - 32.0);
        canvas.centered(snooze, style, ink, words);
        canvas.rounded(stop, theme::RADIUS, INK);
        let ink = if held == Some(1) {
            PATCH
        } else {
            canvas.rounded(stop.inset(2.0), theme::RADIUS - 2.0, PATCH);
            INK
        };
        canvas.centered(stop, text::LABEL, ink, "Arrêter");

        let time = clock.time();
        let greeting = format!("Debout, {}", clock.weekday_name().to_lowercase());
        let detail = if self.ring.is_snoozed() {
            format!("Réveil de {}, repoussé", Clock::at(self.ring.wanted).time())
        } else {
            clock.short_date()
        };
        let hour = canvas.fitted(HOUR, &time, ROOM);
        let title = canvas.fitted(text::TITLE, &greeting, ROOM);
        let small = canvas.fitted(text::LABEL, &detail, ROOM);
        let block = hour.line + 16.0 + title.line + 4.0 + small.line;
        let mut y = BAR + (snooze.y - BAR - block) / 2.0;
        canvas.text(at(MARGIN - 4.0, y), hour, INK, &time);
        y += hour.line + 16.0;
        canvas.text(at(MARGIN, y), title, INK, &greeting);
        y += title.line + 4.0;
        canvas.text(at(MARGIN, y), small, INK, &detail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_rises_and_is_never_silent() {
        let ring = Ring {
            at: 0,
            wanted: 0,
            ignored: 0,
        };
        for (usual, loudest) in [(0, 6), (6, 6), (10, 10)] {
            let mut ringing = Ringing::new(ring);
            let start = ringing.since;
            let mut before = 0;
            for second in 0..40 {
                let now = start + Duration::from_secs(second);
                let beat = ringing.beat(now, usual);
                assert!(ringing.beat(now, usual).is_none(), "une note par seconde");
                let (volume, vibration) = beat.unwrap_or_default();
                assert!(volume >= before.max(1) && (100..=600).contains(&vibration));
                before = volume;
            }
            assert_eq!(before, loudest);
            assert!(!ringing.is_ignored(start) && ringing.is_ignored(start + LIMIT));
        }
    }
}

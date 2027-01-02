//! Le mouvement du disque : il sort de sa pochette et tourne quand il joue, puis ralentit et
//! rentre.

use std::{
    f32::consts::TAU,
    time::{Duration, Instant},
};

/// Tours par seconde : trente-trois tours par minute.
const SPEED: f32 = 33.0 / 60.0;
/// À quel point le disque est pressé de sortir ou de rentrer.
const PULL: f32 = 6.0;
/// Après une plus longue absence, il reprend sans sauter.
const LONGEST: Duration = Duration::from_millis(100);

#[derive(Debug, Default)]
pub struct Motion {
    /// 0 dans sa pochette, 1 sorti.
    out: f32,
    angle: f32,
    last: Option<Instant>,
}

impl Motion {
    /// Avance jusqu'à maintenant. Vrai si quelque chose a bougé.
    pub fn advance(&mut self, now: Instant, playing: bool) -> bool {
        let last = self.last.replace(now).unwrap_or(now);
        if !self.is_moving(playing) {
            return false;
        }
        let spent = now.saturating_duration_since(last).min(LONGEST);
        let spent = spent.as_secs_f32();
        let wanted = if playing { 1.0 } else { 0.0 };
        self.out += (wanted - self.out) * (1.0 - (-PULL * spent).exp());
        if (wanted - self.out).abs() < 0.01 {
            self.out = wanted;
        }
        self.angle = (self.angle + TAU * SPEED * self.out * spent) % TAU;
        true
    }

    /// Vrai s'il reste quelque chose à montrer.
    pub fn is_moving(&self, playing: bool) -> bool {
        playing || self.out > 0.0
    }

    pub fn is_out(&self) -> bool {
        self.out >= 1.0
    }

    pub fn out(&self) -> f32 {
        self.out
    }

    /// En radians.
    pub fn angle(&self) -> f32 {
        self.angle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_out_turns_and_goes_back() {
        let mut motion = Motion::default();
        let mut now = Instant::now();
        assert!(!motion.advance(now, false));
        let mut wait = |motion: &mut Motion, frames: u32, playing| {
            for _ in 0..frames {
                now += Duration::from_millis(40);
                motion.advance(now, playing);
            }
        };
        wait(&mut motion, 30, true);
        assert!(motion.is_out());
        let before = motion.angle();
        wait(&mut motion, 10, true);
        let turned = (motion.angle() - before).rem_euclid(TAU);
        assert!((turned - TAU * SPEED * 0.4).abs() < 0.01, "{turned}");
        wait(&mut motion, 30, false);
        assert!(!motion.is_moving(false) && motion.out() == 0.0);
    }
}

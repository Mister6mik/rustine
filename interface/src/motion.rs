//! Mouvements : un écran glisse au-dessus d'un autre, sous le doigt puis tout seul.
//!
//! Les deux écrans sont des images : rien n'est redessiné pendant le mouvement, qui reste
//! donc fluide. Ce que le geste décide est fait dès que le doigt se lève : la fin du
//! mouvement ne fait que le montrer, et peut être coupée à tout moment.

use std::time::{Duration, Instant};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH},
    theme::{self, Rgb},
};

use crate::{app::BAR, log::log};

/// Durée de la fin d'un mouvement : au moins, et en plus pour un écran entier.
const SHORTEST: Duration = Duration::from_millis(90);
const LONGER: Duration = Duration::from_millis(150);
/// Attente entre deux images.
pub const FRAME: Duration = Duration::from_millis(8);
/// Élan qui suffit à lui seul, et élan contraire qui annule, en unités par milliseconde.
const FLICK: f32 = 0.4;
const RETREAT: f32 = -0.15;
/// Un élan demande quand même un vrai mouvement.
const FLICK_LENGTH: f32 = 24.0;
/// Un doigt arrêté depuis ce temps n'a plus d'élan.
const STILL: Duration = Duration::from_millis(80);
/// Un doigt arrêté ce temps, au moins à cette distance, fait une pause. Il peut trembler un peu.
const PAUSE: Duration = Duration::from_millis(250);
const FAR: f32 = 100.0;
const TREMBLE: f32 = 6.0;

/// Comment l'écran du dessus se déplace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Right,
    Up,
    /// Les deux se suivent, comme deux pages, dans cette bande. Vrai si celui du dessous
    /// arrive par la droite.
    Side(bool, (f32, f32)),
    /// Il apparaît en grandissant depuis cette zone.
    Grow(Rect),
}

/// Fin du mouvement, sans le doigt.
#[derive(Clone, Copy, Debug)]
struct Settle {
    from: f32,
    to: f32,
    since: Instant,
    duration: Duration,
}

/// Deux écrans, et où en est celui du dessus.
pub struct Motion {
    pub beneath: Vec<Rgb>,
    pub layer: Vec<Rgb>,
    way: Way,
    /// Bas de l'écran du dessus.
    bottom: f32,
    /// Chemin parcouru, de 0 (il couvre tout) à `length` (il est parti).
    place: f32,
    length: f32,
    settle: Option<Settle>,
    /// Images montrées depuis que le doigt est levé.
    frames: u32,
}

/// Une image plus longue que cela se voit : c'est noté dans le journal.
const SLOW: Duration = Duration::from_millis(33);

impl Motion {
    /// L'écran `layer`, qui va de la barre d'état à `bottom`, couvre encore `beneath`.
    pub fn new(beneath: Vec<Rgb>, layer: Vec<Rgb>, way: Way, bottom: f32) -> Self {
        Self {
            beneath,
            layer,
            way,
            bottom,
            place: 0.0,
            length: match way {
                Way::Right | Way::Side(..) => WIDTH,
                Way::Up | Way::Grow(_) => bottom - BAR,
            },
            settle: None,
            frames: 0,
        }
    }

    /// Le même, encore invisible.
    pub fn hidden(mut self) -> Self {
        self.place = self.length;
        self
    }

    pub fn length(&self) -> f32 {
        self.length
    }

    pub fn follow(&mut self, place: f32) {
        self.place = place.clamp(0.0, self.length);
    }

    /// Termine tout seul, jusqu'à découvrir l'écran du dessous ou à le couvrir.
    pub fn settle(&mut self, uncovered: bool) {
        let to = if uncovered { self.length } else { 0.0 };
        let left = (to - self.place).abs() / self.length.max(1.0);
        self.settle = Some(Settle {
            from: self.place,
            to,
            since: Instant::now(),
            duration: SHORTEST + LONGER.mul_f32(left.clamp(0.0, 1.0)),
        });
    }

    pub fn is_settling(&self) -> bool {
        self.settle.is_some()
    }

    /// Avance jusqu'à cet instant. Renvoie vrai si le mouvement est fini.
    pub fn advance(&mut self, now: Instant) -> bool {
        let Some(settle) = self.settle else {
            return false;
        };
        let elapsed = now.saturating_duration_since(settle.since);
        let left = 1.0 - elapsed.div_duration_f32(settle.duration).min(1.0);
        // Vite d'abord, puis de plus en plus doucement.
        self.place = settle.to + (settle.from - settle.to) * left.powi(3);
        self.frames += 1;
        let over = elapsed >= settle.duration;
        if over && elapsed / self.frames > SLOW {
            log(&format!(
                "mouvement lent : {} images en {elapsed:?}",
                self.frames
            ));
        }
        over
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        let edge = match self.way {
            Way::Right => {
                let shift = (self.place, 0.0);
                canvas.slide(&self.beneath, &self.layer, (BAR, self.bottom), shift);
                Rect::new(self.place - 2.0, BAR, 2.0, self.bottom - BAR)
            }
            Way::Up => {
                let shift = (0.0, -self.place);
                canvas.slide(&self.beneath, &self.layer, (BAR, self.bottom), shift);
                Rect::new(0.0, self.bottom - self.place - 2.0, WIDTH, 2.0)
            }
            Way::Side(from_right, band) => {
                // Le point de la page change à mi-chemin.
                let around = if self.place < self.length / 2.0 {
                    &self.layer
                } else {
                    &self.beneath
                };
                let (left, right, shift) = if from_right {
                    (&self.layer, &self.beneath, self.place)
                } else {
                    (&self.beneath, &self.layer, self.length - self.place)
                };
                canvas.pages(around, (left, right), band, shift);
                return;
            }
            Way::Grow(from) => {
                let grown = 1.0 - self.place / self.length.max(1.0);
                let mix = |start: f32, end: f32| start + (end - start) * grown;
                let (left, top) = (mix(from.x, 0.0), mix(from.y, BAR));
                let right = mix(from.x + from.w, WIDTH);
                let bottom = mix(from.y + from.h, self.bottom);
                let window = Rect::new(left, top, right - left, bottom - top);
                canvas.reveal(&self.beneath, &self.layer, window);
                let (w, h) = (window.w, window.h);
                for edge in [
                    Rect::new(left, top, w, 2.0),
                    Rect::new(left, bottom - 2.0, w, 2.0),
                    Rect::new(left, top, 2.0, h),
                    Rect::new(right - 2.0, top, 2.0, h),
                ] {
                    canvas.fill(edge, theme::OUTLINE);
                }
                return;
            }
        };
        // Les deux écrans ont le même fond : un trait les sépare.
        if self.place > 0.0 && edge.y > BAR - 1.0 {
            canvas.fill(edge, theme::OUTLINE);
        }
    }
}

/// Le doigt qui mène un mouvement.
#[derive(Clone, Copy, Debug)]
pub struct Lead {
    pub start: Point,
    /// Chemin à parcourir pour que le geste compte.
    enough: f32,
    along: f32,
    speed: f32,
    /// Dernière mesure de l'élan, et chemin à ce moment.
    measured: (Instant, f32),
    /// Depuis quand le doigt ne bouge presque plus, et où.
    still: (Instant, f32),
}

impl Lead {
    pub fn new(start: Point, enough: f32) -> Self {
        Self {
            start,
            enough,
            along: 0.0,
            speed: 0.0,
            measured: (Instant::now(), 0.0),
            still: (Instant::now(), 0.0),
        }
    }

    /// Le doigt a parcouru `along` dans le sens du geste.
    pub fn moved(&mut self, along: f32, now: Instant) {
        let returns = along < self.along;
        self.along = along;
        if (along - self.still.1).abs() > TREMBLE {
            self.still = (now, along);
        }
        let (since, before) = self.measured;
        let elapsed = now.saturating_duration_since(since);
        // Plusieurs positions peuvent arriver ensemble.
        if elapsed >= Duration::from_millis(4) {
            self.speed = (along - before) / (1000.0 * elapsed.as_secs_f32());
            self.measured = (now, along);
        }
        // La mesure a pu commencer avant un aller trop rapide pour être vu.
        if returns {
            self.speed = self.speed.min(0.0);
        }
    }

    /// Moment où le doigt sera resté assez longtemps immobile, loin de son départ.
    pub fn pause(&self) -> Option<Instant> {
        (self.along >= FAR).then(|| self.still.0 + PAUSE)
    }

    /// Vrai si le geste compte, quand le doigt se lève.
    pub fn is_enough(&self, now: Instant) -> bool {
        let fresh = now.saturating_duration_since(self.measured.0) < STILL;
        let speed = if fresh { self.speed } else { 0.0 };
        if speed >= FLICK && self.along >= FLICK_LENGTH {
            true
        } else {
            speed > RETREAT && self.along >= self.enough
        }
    }
}

#[cfg(test)]
mod tests {

    use appli::canvas::at;

    use super::*;

    #[test]
    fn distance_or_speed_decides() {
        let start = Instant::now();
        let after = |milliseconds| start + Duration::from_millis(milliseconds);
        let lead = |moves: &[(u64, f32)]| {
            let mut lead = Lead::new(at(0.0, 0.0), 60.0);
            lead.measured = (start, 0.0);
            for (when, along) in moves {
                lead.moved(*along, after(*when));
            }
            lead
        };
        assert!(!lead(&[(200, 50.0)]).is_enough(after(210)), "trop court");
        assert!(lead(&[(500, 70.0)]).is_enough(after(510)), "assez loin");
        assert!(lead(&[(60, 30.0)]).is_enough(after(70)), "un coup sec");
        assert!(!lead(&[(60, 30.0)]).is_enough(after(300)), "puis arrêté");
        let back = lead(&[(300, 200.0), (350, 150.0)]);
        assert!(!back.is_enough(after(360)), "le doigt revient");
        let back = lead(&[(1, 146.0), (40, 26.0)]);
        assert!(
            !back.is_enough(after(41)),
            "même après un aller trop rapide"
        );
    }

    #[test]
    fn the_screen_above_moves_then_leaves() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1560)?;
        canvas.clear(theme::PATCH);
        let beneath = canvas.snapshot();
        canvas.clear(theme::VALVE);
        let (over, under) = (Some(theme::VALVE.rgb(false)), Some(theme::PATCH.rgb(false)));
        let mut motion = Motion::new(beneath, canvas.snapshot(), Way::Right, 780.0);
        motion.follow(100.0);
        motion.draw(&mut canvas);
        assert_eq!(canvas.pixel(90.0, 400.0), under);
        assert_eq!(canvas.pixel(99.0, 400.0), Some(theme::OUTLINE.rgb(false)));
        assert_eq!(canvas.pixel(110.0, 400.0), over);
        assert_eq!(canvas.pixel(200.0, 10.0), under, "la barre ne glisse pas");
        motion.way = Way::Up;
        motion.length = 748.0;
        motion.draw(&mut canvas);
        assert_eq!(canvas.pixel(90.0, 670.0), over);
        assert_eq!(canvas.pixel(90.0, 690.0), under);
        motion.settle(true);
        assert!(!motion.advance(Instant::now()));
        assert!(motion.advance(Instant::now() + Duration::from_secs(1)));
        motion.draw(&mut canvas);
        assert_eq!(canvas.pixel(90.0, 40.0), under);
        motion.way = Way::Side(true, (100.0, 700.0));
        motion.length = WIDTH;
        motion.follow(100.0);
        motion.draw(&mut canvas);
        assert_eq!(canvas.pixel(259.0, 400.0), over);
        assert_eq!(canvas.pixel(261.0, 400.0), under, "l'autre page suit");
        assert_eq!(canvas.pixel(300.0, 50.0), over, "le reste attend");
        motion.way = Way::Side(false, (100.0, 700.0));
        motion.draw(&mut canvas);
        assert_eq!(canvas.pixel(99.0, 400.0), under);
        assert_eq!(canvas.pixel(101.0, 400.0), over);
        motion.length = 748.0;
        motion.follow(748.0);
        motion.way = Way::Grow(Rect::new(16.0, 400.0, 158.0, 112.0));
        motion.draw(&mut canvas);
        assert_eq!(canvas.pixel(90.0, 450.0), over);
        assert_eq!(canvas.pixel(90.0, 390.0), under);
        Ok(())
    }
}

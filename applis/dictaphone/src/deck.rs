//! L'écran qui enregistre : la pastille suit la voix, et laisse un trait par instant.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons::{self, Icon},
    text,
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};

use crate::{
    recorder::{Live, PACE, STROKES},
    tape::RATE,
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const TIME: f32 = 92.0;
const BAND: Rect = Rect::new(MARGIN, 236.0, ROOM, 150.0);
/// Entre deux traits.
const STEP: f32 = 9.57;
/// Traits montrés avant que la bande défile.
const SHOWN: usize = STROKES - 1;
/// Milieu des boutons, depuis le bas.
const BUTTONS: f32 = 96.0;
const SMALL: f32 = 32.0;
/// Sous cette force, le micro n'entend sans doute rien. Une voix est dix fois plus forte.
const QUIET: u16 = 300;
/// Échantillons à attendre avant de le dire.
const PATIENCE: u64 = 4 * RATE as u64;

/// Ce que l'utilisateur a choisi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// La croix : la question se pose.
    Ask,
    Keep,
    Pause,
    /// Réponse à la question : jeter, ou non.
    Discard(bool),
    /// Essayer un autre branchement du micro.
    Rewire,
}

#[derive(Default)]
pub struct Deck {
    press: Press,
    places: Vec<(Rect, Choice)>,
    /// « Jeter ? » est demandé.
    pub asking: bool,
    /// Le micro s'est arrêté tout seul.
    pub deaf: bool,
    /// Ce que l'écran dit déjà : la seconde, et si le micro n'entend rien.
    told: Option<(u64, bool)>,
}

/// Bouton rond de la couleur de la pastille.
pub fn round(canvas: &mut Canvas, center: Point, radius: f32, icon: &Icon, pressed: bool) {
    let big = radius > SMALL;
    let (paper, ink) = match (pressed, big) {
        (true, _) => (theme::TEXT, theme::BACKGROUND),
        (false, true) => (theme::PATCH, theme::ON_PATCH),
        (false, false) => (theme::SURFACE_HIGH, theme::TEXT),
    };
    let side = if big { 52.0 } else { 28.0 };
    canvas.disc(center, radius, paper);
    let corner = at(center.x - side / 2.0, center.y - side / 2.0);
    icons::draw(canvas, icon, corner, side, ink);
}

/// « 01:24 », ou « 1:01:24 ».
fn time(samples: u64) -> String {
    let seconds = samples / u64::from(RATE);
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let short = format!("{minutes:02}:{:02}", seconds % 60);
    if hours == 0 {
        short
    } else {
        format!("{hours}:{short}")
    }
}

impl Deck {
    pub fn release(&mut self) {
        self.press = Press::default();
    }

    /// Vrai si le doigt tient un bouton.
    pub fn pressed(&self) -> Option<usize> {
        self.press.current()
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        let places: Vec<_> = self.places.iter().map(|(place, _)| *place).collect();
        let index = self.press.handle(touch, &places)?;
        self.places.get(index).map(|(_, choice)| *choice)
    }

    /// Dessine tout si `full`, ou seulement ce qui avance.
    pub fn draw(&mut self, canvas: &mut Canvas, live: &Live, full: bool) {
        let quiet = live.heard > PATIENCE && live.loudest < QUIET && !live.paused;
        let told = Some((live.samples / u64::from(RATE), quiet));
        if std::mem::replace(&mut self.told, told) == told && !full {
            let band = Rect::new(0.0, BAND.y, WIDTH, BAND.h);
            canvas.fill(band, theme::BACKGROUND);
            draw_voice(canvas, live);
            return;
        }
        canvas.clear(theme::BACKGROUND);
        self.places.clear();
        let words = time(live.samples);
        let style = canvas.fitted(text::HOUR, &words, ROOM);
        canvas.figures(at(MARGIN, TIME), style, theme::TEXT, &words);
        let (words, color) = match (self.asking, self.deaf, live.paused) {
            (true, ..) => ("Jeter cet enregistrement ?", theme::DANGER),
            (_, true, _) => ("Le micro s'est arrêté", theme::DANGER),
            (_, _, true) => ("En pause", theme::TEXT_SOFT),
            _ => ("J'enregistre", theme::TEXT_SOFT),
        };
        let place = at(MARGIN, TIME + style.line + 8.0);
        canvas.paragraph(place, text::LABEL, color, words, ROOM);
        draw_voice(canvas, live);
        if (quiet || self.deaf) && !self.asking {
            self.draw_help(canvas);
        }
        let middle = canvas.height() - BUTTONS;
        if self.asking {
            let labels = [("Continuer", Kind::Secondary), ("Jeter", Kind::Danger)];
            let places = widgets::pair(middle - TOUCH / 2.0);
            for (index, (place, (label, kind))) in places.into_iter().zip(labels).enumerate() {
                let pressed = self.press.current() == Some(index);
                widgets::button(canvas, place, kind, None, label, pressed);
                self.places.push((place, Choice::Discard(index == 1)));
            }
            return;
        }
        let pause = if live.paused {
            icons::MICROPHONE
        } else {
            icons::PAUSE
        };
        for (x, radius, icon, choice) in [
            (84.0, SMALL, icons::CLOSE, Choice::Ask),
            (WIDTH / 2.0, 56.0, icons::DONE, Choice::Keep),
            (276.0, SMALL, pause, Choice::Pause),
        ] {
            let pressed = self.press.current() == Some(self.places.len());
            round(canvas, at(x, middle), radius, &icon, pressed);
            let zone = Rect::new(x - radius, middle - radius, 2.0 * radius, 2.0 * radius);
            self.places.push((zone, choice));
        }
    }

    fn draw_help(&mut self, canvas: &mut Canvas) {
        let words = if self.deaf {
            "Ce qui est déjà dit est gardé."
        } else {
            "Je n'entends presque rien. Parle, et si aucun trait ne monte :"
        };
        let place = at(MARGIN, BAND.y + BAND.h + 12.0);
        let used = canvas.paragraph(place, text::DETAIL, theme::TEXT_SOFT, words, ROOM);
        let place = Rect::new(MARGIN, place.y + used + 8.0, ROOM, TOUCH);
        let pressed = self.press.current() == Some(0);
        let label = "Essayer un autre branchement";
        widgets::button(canvas, place, Kind::Secondary, None, label, pressed);
        self.places.push((place, Choice::Rewire));
    }
}

/// Les derniers instants, la pastille, puis ce qui vient.
fn draw_voice(canvas: &mut Canvas, live: &Live) {
    let middle = BAND.center().y;
    let left = BAND.x + 6.0;
    // Entre deux traits, tout glisse : l'image n'avance pas par à-coups.
    let part = if live.paused {
        1.0
    } else {
        (live.at.elapsed().as_secs_f32() / PACE).min(1.0)
    };
    let full = live.strokes.len() > SHOWN;
    let slide = if full { STEP * part } else { 0.0 };
    let mut x = left - slide;
    for force in &live.strokes {
        let half = 2.0 + 61.0 * force;
        // Un trait qui sort par la gauche s'efface d'un coup, pour rester dans la marge.
        if x >= left - STEP / 2.0 {
            let ends = [at(x, middle - half), at(x, middle + half)];
            canvas.stroke(&ends, 5.0, theme::TEXT);
        }
        x += STEP;
    }
    let force = live.strokes.last().copied().unwrap_or(0.0);
    let color = if live.paused {
        theme::OUTLINE
    } else {
        theme::PATCH
    };
    let mut dot = x + STEP;
    while dot < BAND.x + BAND.w {
        canvas.disc(at(dot, middle), 2.5, theme::LINE);
        dot += STEP;
    }
    // Un bord de la couleur du fond la détache du dernier trait.
    let radius = if live.paused {
        11.0
    } else {
        11.0 + 5.0 * force
    };
    let center = at(x + 3.0, middle);
    let edge: Color = theme::BACKGROUND;
    canvas.disc(center, radius + 3.0, edge);
    canvas.disc(center, radius, color);
}

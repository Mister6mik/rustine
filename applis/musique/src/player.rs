//! L'écoute : la pochette, le disque qui en sort, et les boutons.

use std::{sync::Arc, time::Instant};

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons, text,
    theme::{self, MARGIN, Rgb},
    widgets::{self, Kind, Phase, TOUCH, Touch},
};

use crate::{
    library::{Cover, Disc},
    motion::Motion,
    sleeve::{self, LARGE},
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Haut de la pochette, et milieu du disque.
const SLEEVE: f32 = 28.0;
const CENTER: (f32, f32) = (238.0, 148.0);
const RADIUS: f32 = 104.0;
/// De combien le disque rentre dans sa pochette quand il ne joue pas.
const INSIDE: f32 = 40.0;
/// La bande de l'écran où le disque tourne.
const BAND: (f32, f32) = (SLEEVE - 4.0, 272.0);
const WORDS: f32 = 288.0;

/// Tout le reste est compté depuis le bas.
const TRACK: f32 = 292.0;
const TIMES: f32 = 272.0;
const MIDDLE: f32 = 176.0;
const SMALL: f32 = 56.0;
const BIG: f32 = 88.0;
const APART: f32 = 24.0;

/// Ce que l'utilisateur demande.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// Titre suivant, ou précédent.
    Step(bool),
    Toggle,
    /// Aller à cet endroit du titre, de 0 à 1.
    Seek(f32),
    /// Voir les titres du disque.
    Tracks,
    /// Le bouton qui lève l'obstacle.
    Help,
}

/// Ce qui empêche d'écouter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Ce Rustine ne sait pas partager les fichiers reçus.
    Old,
    Unasked,
    Refused,
    /// La collection se lit encore.
    Reading,
    /// Aucun disque.
    Empty,
}

/// Ce que montre l'écran.
#[derive(Clone, Debug)]
pub struct View {
    pub disc: Arc<Disc>,
    pub cover: Option<Arc<Cover>>,
    pub index: usize,
    /// Seconde du titre.
    pub place: u32,
    pub playing: bool,
}

/// Ce que tient le doigt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    Button(usize),
    /// Le curseur, de 0 à 1.
    Slider(f32),
}

/// Ce qui change l'image : de quoi ne redessiner que le nécessaire.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    top: (Arc<Disc>, usize, bool, bool),
    bottom: (u32, Option<Hold>, bool),
}

#[derive(Default)]
pub struct Player {
    hold: Option<(usize, Hold)>,
    inside: bool,
    /// Où sont les boutons, et la piste du curseur.
    places: Vec<(Rect, Wish)>,
    track: Option<Rect>,
    shown: Option<Shown>,
    motion: Motion,
    /// Le disque sorti de sa pochette, sans ce qui tourne : il n'est dessiné qu'une fois.
    still: Option<Vec<Rgb>>,
    told: Option<(Obstacle, bool)>,
}

/// « 4:05 ».
pub fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "entre 0 et la durée d'un titre"
)]
fn part(fraction: f32, whole: u32) -> u32 {
    (fraction * whole as f32) as u32
}

impl Player {
    pub fn release(&mut self) {
        self.hold = None;
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Wish> {
        if touch.phase == Phase::Down {
            if self.hold.is_some() {
                return None;
            }
            self.inside = true;
            let button = self.places.iter().position(|(r, _)| r.contains(touch.at));
            let slider = self.track.filter(|track| {
                let reach = TOUCH / 2.0;
                let zone = Rect::new(0.0, track.center().y - reach, WIDTH, TOUCH);
                zone.contains(touch.at)
            });
            let slider = slider.map(|track| Hold::Slider(widgets::slider_value(track, touch.at.x)));
            let hold = button.map(Hold::Button).or(slider)?;
            self.hold = Some((touch.finger, hold));
            return None;
        }
        let (finger, hold) = self.hold.filter(|(finger, _)| *finger == touch.finger)?;
        let up = touch.phase == Phase::Up;
        let wish = match hold {
            Hold::Button(index) => {
                let (place, wish) = self.places.get(index).copied()?;
                self.inside = place.contains(touch.at);
                (up && self.inside).then_some(wish)
            }
            Hold::Slider(_) => {
                let value = widgets::slider_value(self.track?, touch.at.x);
                self.hold = Some((finger, Hold::Slider(value)));
                up.then_some(Wish::Seek(value))
            }
        };
        if up {
            self.hold = None;
        }
        wish
    }

    /// Vrai si l'image bouge.
    pub fn is_moving(&self, playing: bool) -> bool {
        self.motion.is_moving(playing)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, view: &View, full: bool) {
        let shown = Shown {
            top: (
                Arc::clone(&view.disc),
                view.index,
                view.playing,
                view.cover.is_some(),
            ),
            bottom: (view.place, self.hold.map(|(_, hold)| hold), self.inside),
        };
        let old = self.shown.take().filter(|_| !full);
        self.told = None;
        let same_top = old.as_ref().is_some_and(|old| old.top == shown.top);
        if old.as_ref() != Some(&shown) {
            let bottom = canvas.height();
            if !same_top {
                canvas.clear(theme::BACKGROUND);
                draw_words(canvas, view, bottom - TRACK - 24.0);
                self.still = None;
            }
            canvas.fill(
                Rect::new(0.0, bottom - TRACK - 20.0, WIDTH, TRACK + 20.0),
                theme::BACKGROUND,
            );
            self.draw_progress(canvas, view);
            self.draw_buttons(canvas, view);
        }
        // Un nouveau disque sort de sa pochette depuis le fond.
        let same_disc = old.is_none_or(|old| Arc::ptr_eq(&old.top.0, &view.disc));
        if !same_disc {
            self.motion = Motion::default();
        }
        if self.motion.advance(Instant::now(), view.playing) || !same_top || !same_disc {
            self.draw_record(canvas, view);
        }
        self.shown = Some(shown);
    }

    /// La pochette et le disque, là où il en est.
    fn draw_record(&mut self, canvas: &mut Canvas, view: &View) {
        let (title, cover) = (&*view.disc.title, view.cover.as_deref());
        let center = at(CENTER.0 - INSIDE * (1.0 - self.motion.out()), CENTER.1);
        if let Some(still) = self.still.as_ref().filter(|_| self.motion.is_out()) {
            let rows = row(canvas, BAND.0)..row(canvas, BAND.1);
            canvas.paste(0.0, still, rows);
        } else {
            let band = Rect::new(0.0, BAND.0, WIDTH, BAND.1 - BAND.0);
            canvas.fill(band, theme::BACKGROUND);
            sleeve::draw_record(canvas, center, RADIUS);
            sleeve::draw_sleeve(canvas, at(MARGIN, SLEEVE), LARGE, title, cover);
            if self.motion.is_out() {
                self.still = Some(canvas.snapshot());
            }
        }
        let angle = self.motion.angle();
        sleeve::draw_glints(canvas, center, angle, MARGIN + LARGE);
        sleeve::draw_label(canvas, center, title, cover.is_some(), view.playing);
        sleeve::draw_mark(canvas, center, angle);
    }

    fn draw_progress(&mut self, canvas: &mut Canvas, view: &View) {
        let bottom = canvas.height();
        let seconds = view.disc.tracks.get(view.index).map_or(0, |t| t.seconds);
        let mut place = view.place.min(seconds.max(view.place));
        let mut percent = (u64::from(place) * 100).checked_div(u64::from(seconds));
        if let Some((_, Hold::Slider(value))) = self.hold {
            place = part(value, seconds);
            percent = Some(u64::from(part(value, 100)));
        }
        let track = Rect::new(MARGIN, bottom - TRACK, ROOM, 8.0);
        let y = bottom - TIMES;
        let passed = clock(place);
        canvas.figures(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, &passed);
        // Certains fichiers ne disent pas leur durée : on n'y avance pas au doigt.
        self.track = (seconds > 0).then_some(track);
        if let Some(percent) = percent {
            let percent = u8::try_from(percent).unwrap_or(100).min(100);
            widgets::slider(canvas, track, percent);
            let whole = clock(seconds);
            let x = WIDTH - MARGIN - canvas.measure_figures(text::DETAIL, &whole);
            canvas.figures(at(x, y), text::DETAIL, theme::TEXT_SOFT, &whole);
        }
    }

    fn draw_buttons(&mut self, canvas: &mut Canvas, view: &View) {
        let bottom = canvas.height();
        let held = self.hold.filter(|_| self.inside).map(|(_, hold)| hold);
        self.places.clear();
        let (middle, y) = (WIDTH / 2.0, bottom - MIDDLE);
        let far = BIG / 2.0 + APART + SMALL / 2.0;
        let toggle = if view.playing {
            icons::PAUSE
        } else {
            icons::PLAY
        };
        for (index, (x, side, icon, wish)) in [
            (middle - far, SMALL, icons::BACK, Wish::Step(false)),
            (middle, BIG, toggle, Wish::Toggle),
            (middle + far, SMALL, icons::OPEN, Wish::Step(true)),
        ]
        .into_iter()
        .enumerate()
        {
            let (paper, ink) = match (held == Some(Hold::Button(index)), index) {
                (true, _) => (theme::TEXT, theme::BACKGROUND),
                (false, 1) => (theme::PATCH, theme::ON_PATCH),
                (false, _) => (theme::SURFACE, theme::TEXT),
            };
            canvas.disc(at(x, y), side / 2.0, paper);
            let size = if index == 1 { 40.0 } else { 28.0 };
            let corner = at(x - size / 2.0, y - size / 2.0);
            icons::draw(canvas, &icon, corner, size, ink);
            let half = side / 2.0;
            self.places
                .push((Rect::new(x - half, y - half, side, side), wish));
        }
        let place = Rect::new(MARGIN, bottom - MARGIN - TOUCH, ROOM, TOUCH);
        let label = format!(
            "Voir les titres, {} sur {}",
            view.index + 1,
            view.disc.tracks.len()
        );
        let pressed = held == Some(Hold::Button(3));
        widgets::button(canvas, place, Kind::Secondary, None, &label, pressed);
        self.places.push((place, Wish::Tracks));
    }

    /// Rien à écouter : pourquoi, et quoi faire.
    pub fn draw_obstacle(&mut self, canvas: &mut Canvas, obstacle: Obstacle, full: bool) {
        let pressed = self.hold.is_some() && self.inside;
        if !full && self.told == Some((obstacle, pressed)) {
            return;
        }
        (self.told, self.shown, self.track) = (Some((obstacle, pressed)), None, None);
        self.places.clear();
        let (title, detail, button) = match obstacle {
            Obstacle::Old => (
                "Rustine 24 est nécessaire",
                "Cette version ne sait pas encore partager les fichiers reçus. La nouvelle se \
                 trouve dans les Réglages, à la ligne Version de Rustine.",
                None,
            ),
            Obstacle::Unasked => (
                "Ta musique est dans les fichiers reçus",
                "Rustine attend ton accord.",
                Some("Demander l'accès"),
            ),
            Obstacle::Refused => (
                "Les fichiers reçus sont refusés à Musique",
                "Tu peux les autoriser dans les Réglages, à la ligne Accès aux fichiers.",
                None,
            ),
            Obstacle::Reading => (
                "Je range tes disques",
                "La première fois prend un moment.",
                None,
            ),
            Obstacle::Empty => (
                "Aucun disque",
                "Envoie tes fichiers avec Dépôt.",
                Some("Ouvrir Dépôt"),
            ),
        };
        canvas.clear(theme::BACKGROUND);
        let center = at(CENTER.0, CENTER.1);
        sleeve::draw_record(canvas, center, RADIUS);
        sleeve::draw_sleeve(canvas, at(MARGIN, SLEEVE), LARGE, "Musique", None);
        sleeve::draw_label(canvas, center, "Musique", false, false);
        let place = at(MARGIN, WORDS);
        let used = canvas.paragraph(place, text::TITLE, theme::TEXT, title, ROOM) + 8.0;
        let place = at(MARGIN, place.y + used);
        canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, detail, ROOM);
        if let Some(label) = button {
            let place = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, ROOM, TOUCH);
            widgets::button(canvas, place, Kind::Main, None, label, pressed);
            self.places.push((place, Wish::Help));
        }
    }
}

/// La ligne de l'image à `y` unités du haut.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "une image a quelques milliers de lignes"
)]
fn row(canvas: &Canvas, y: f32) -> usize {
    (y * canvas.size().1 as f32 / canvas.height()).round() as usize
}

/// Ce qui joue.
fn draw_words(canvas: &mut Canvas, view: &View, bottom: f32) {
    let title = &*view.disc.title;
    let Some(track) = view.disc.tracks.get(view.index) else {
        return;
    };
    let (name, under) = (canvas.sized(text::TITLE), canvas.sized(text::LABEL));
    let room = bottom - WORDS - under.line;
    let words = canvas.shortened(name, &track.title, 2.0 * ROOM - 40.0);
    let mut lines = canvas.wrap(name, &words, ROOM);
    if name.line * 2.0 > room || lines.len() > 2 {
        lines = vec![canvas.shortened(name, &track.title, ROOM)];
    }
    let mut y = WORDS;
    for line in lines {
        canvas.text(at(MARGIN, y), name, theme::TEXT, &line);
        y += name.line;
    }
    let artist = if track.artist.is_empty() {
        title
    } else {
        &track.artist
    };
    let under = text::BODY.grown(under.size / text::LABEL.size);
    let artist = canvas.shortened(under, artist, ROOM);
    canvas.text(at(MARGIN, y + 2.0), under, theme::TEXT_SOFT, &artist);
}
